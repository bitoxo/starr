//! Jellyfin adapter: [`Probe`] and [`Library`] (read-only availability
//! and "open in" links) and [`Accounts`] (reads, and writes
//! via [`mediabrowser::writes`]) and [`Scan`] ([`scan`]).
//!
//! Facts used here and their evidence: `docs/concept/capabilities.md`,
//! section "Jellyfin".

use std::time::Duration;

use secrecy::SecretString;
use starr_adapter_kit::mediabrowser::writes::{self, Flavor};
use starr_adapter_kit::mediabrowser::{
    self, AlbumTracks, GrantKey, LibraryContents, LibraryUser, Lockout, SystemInfo, VirtualFolder,
    scan,
};
use starr_adapter_kit::{AuthScheme, ServiceClient};
use starr_core::accounts::{
    AccountRules, Accounts, CreateOutcome, DeletePlan, DisableMode, NameMatching, NewAccount,
    NonEmpty, RemoteAccount, VisibilityGranularity,
};
use starr_core::adapters::{
    AdapterDescriptor, AdapterError, Budgets, Capability, IdentityRule, Listing, Probe,
    ProbeReport, RateLimit, SecretClass, Version,
};
use starr_core::library::{ItemLink, Library, MediaItem, MediaLibrary, encode_component};
use starr_core::scan::{Scan, ScanState};

/// Jellyfin 12 accepts only this header form by default (10.11 also takes
/// the legacy ones).
pub const AUTH: AuthScheme = AuthScheme::MediaBrowserToken;

/// The `ProductName` Jellyfin reports; Emby reports none.
pub const PRODUCT_NAME: &str = "Jellyfin Server";

/// Cheapest authenticated call that reports product, version and server ID
/// (`/System/Info/Public` would not prove the key).
const INFO_PATH: &str = "System/Info";

/// A Jellyfin lockout after failed logins sets `IsDisabled` (`capabilities.md`).
const LOCKOUT: Lockout = Lockout::DisablesAccount;

/// From here on `ChildCount` counts the disc folders of an album that has
/// some, not its tracks (seen on 12.0 and 12.4; 10.11.0 and 10.11.11 count
/// the tracks).
const COUNTS_DISC_FOLDERS: Version = Version::new(12, 0, 0, 0);

pub const DESCRIPTOR: AdapterDescriptor = AdapterDescriptor {
    type_id: "jellyfin",
    display_name: "Jellyfin",
    capabilities: &[
        Capability::Libraries,
        Capability::Accounts,
        Capability::Scan,
    ],
    // Verified 10.11.11, 12.1.0–12.3.0; 12.4 only updated .NET (release
    // notes).
    min_version: Version::new(10, 11, 0, 0),
    budgets: Budgets {
        // Jellyfin documents no rate limit; item queries are database work
        // on small home servers.
        rate_limit: RateLimit {
            requests: 10,
            per: Duration::from_secs(1),
        },
        login_limit: None,
        expensive_endpoints: &["Items"],
    },
    identity: IdentityRule::RemoteId,
    // An admin API key: opened only by the worker.
    secret_class: SecretClass::ServiceCredential,
    lists: &[],
};

#[derive(Debug)]
pub struct Jellyfin {
    client: ServiceClient,
    user: LibraryUser,
    contents: LibraryContents,
}

impl Jellyfin {
    #[must_use]
    pub fn new(client: ServiceClient) -> Self {
        Self {
            client,
            user: LibraryUser::default(),
            contents: LibraryContents::default(),
        }
    }

    async fn info(&self) -> Result<SystemInfo, AdapterError> {
        let info: SystemInfo = self.client.get_json(INFO_PATH).await?;
        // An Emby server answers the same path with the same shape, minus
        // the product name.
        match info.product_name.as_deref() {
            Some(PRODUCT_NAME) => Ok(info),
            Some(other) => Err(AdapterError::Unknown(format!(
                "the service at this URL is {:?}, not Jellyfin",
                self.client.redactor().redact(other)
            ))),
            None => Err(AdapterError::Unknown(
                "the service at this URL is not Jellyfin (no product name; Emby?)".to_owned(),
            )),
        }
    }

    async fn version(&self) -> Result<Version, AdapterError> {
        let info = self.info().await?;
        info.version.parse().map_err(|_| {
            AdapterError::Unknown(format!(
                "unparseable version {:?}",
                self.client.redactor().redact(&info.version)
            ))
        })
    }

    /// How this server tells the tracks of an album. Not the same question
    /// for all: Jellyfin 10.11.0 took 40 ms per album for the recursive
    /// count, longer for a page of them than Starr waits; 12.4 takes 0.1 ms.
    async fn album_tracks(&self) -> Result<AlbumTracks, AdapterError> {
        Ok(if self.version().await? < COUNTS_DISC_FOLDERS {
            AlbumTracks::Children
        } else {
            AlbumTracks::Recursive
        })
    }
}

impl Probe for Jellyfin {
    fn descriptor(&self) -> &'static AdapterDescriptor {
        &DESCRIPTOR
    }

    async fn probe(&self) -> Result<ProbeReport, AdapterError> {
        let version = self.version().await?;
        DESCRIPTOR.check_version(version)?;
        Ok(ProbeReport { version })
    }
}

impl Library for Jellyfin {
    async fn server_id(&self) -> Result<Option<String>, AdapterError> {
        Ok(Some(self.info().await?.id))
    }

    async fn libraries(&self) -> Result<Listing<MediaLibrary>, AdapterError> {
        let folders: Vec<VirtualFolder> = self.client.get_json("Library/VirtualFolders").await?;
        let listing = mediabrowser::libraries(folders, GrantKey::ItemId);
        self.contents.remember(&listing);
        Ok(listing)
    }

    /// Albums of a music library, else movies and series (a library this
    /// adapter has not listed counts as one of movies and series).
    async fn items(&self, library_id: &str) -> Result<Listing<MediaItem>, AdapterError> {
        let user = [("UserId", self.user.get(&self.client).await?)];
        let tracks = if self.contents.is_music(library_id) {
            self.album_tracks().await?
        } else {
            AlbumTracks::Children
        };
        mediabrowser::library_items(
            &self.client,
            "Items",
            library_id,
            &user,
            &self.contents,
            tracks,
        )
        .await
    }

    /// `…/web/#/details?id=<id>&serverId=<serverId>`, as jellyfin-web's
    /// router builds item links; `serverId` is optional there.
    fn item_url(link: &ItemLink<'_>) -> String {
        let mut url = format!(
            "{}/web/#/details?id={}",
            link.public_url.trim_end_matches('/'),
            encode_component(link.remote_id)
        );
        if let Some(server) = link.server_id {
            url.push_str("&serverId=");
            url.push_str(&encode_component(server));
        }
        url
    }
}

impl Scan for Jellyfin {
    async fn scan_state(&self, libraries: &[String]) -> Result<ScanState, AdapterError> {
        scan::state(&self.client, libraries).await
    }

    async fn start_scan(&self, libraries: &[String]) -> Result<(), AdapterError> {
        scan::start(&self.client, libraries).await
    }
}

/// What Jellyfin accounts can do (`capabilities.md`, Jellyfin).
pub const ACCOUNT_RULES: AccountRules = AccountRules {
    disable: DisableMode::Flag,
    // `DELETE /Users/{id}`, only for a due deletion order.
    delete: true,
    visibility: VisibilityGranularity::PerLibrary,
    username_matching: NameMatching::CaseInsensitive,
    // Every password change revokes the account's tokens.
    password_change_signs_out: true,
};

const FLAVOR: Flavor = Flavor::Jellyfin;

impl Accounts for Jellyfin {
    fn account_rules(&self) -> &'static AccountRules {
        &ACCOUNT_RULES
    }

    async fn create_account(&self, new: &NewAccount<'_>) -> Result<CreateOutcome, AdapterError> {
        writes::create_account(&self.client, FLAVOR, new).await
    }

    async fn set_enabled(
        &self,
        remote_id: &str,
        enabled: bool,
    ) -> Result<RemoteAccount, AdapterError> {
        writes::set_enabled(&self.client, FLAVOR, remote_id, enabled).await
    }

    async fn set_libraries(
        &self,
        remote_id: &str,
        libraries: &NonEmpty<String>,
    ) -> Result<RemoteAccount, AdapterError> {
        writes::set_libraries(&self.client, FLAVOR, remote_id, libraries).await
    }

    async fn set_password(
        &self,
        remote_id: &str,
        password: &SecretString,
    ) -> Result<(), AdapterError> {
        writes::set_password(&self.client, FLAVOR, remote_id, password).await
    }

    async fn delete_account(&self, remote_id: &str, plan: &DeletePlan) -> Result<(), AdapterError> {
        writes::delete_account(&self.client, FLAVOR, remote_id, plan).await
    }

    async fn accounts(&self) -> Result<Listing<RemoteAccount>, AdapterError> {
        mediabrowser::list_accounts(&self.client, LOCKOUT).await
    }

    async fn account(&self, remote_id: &str) -> Result<RemoteAccount, AdapterError> {
        mediabrowser::read_account(&self.client, remote_id, LOCKOUT).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn item_links_point_at_the_web_client() {
        let link = ItemLink {
            public_url: "https://watch.example.com/jf/",
            server_id: Some("a1b2"),
            remote_id: "f137a2dd21bbc1b99aa5c0f6bf02a805",
        };
        assert_eq!(
            Jellyfin::item_url(&link),
            "https://watch.example.com/jf/web/#/details?id=f137a2dd21bbc1b99aa5c0f6bf02a805&serverId=a1b2"
        );
        let link = ItemLink {
            server_id: None,
            remote_id: "x&y",
            ..link
        };
        assert_eq!(
            Jellyfin::item_url(&link),
            "https://watch.example.com/jf/web/#/details?id=x%26y"
        );
    }
}
