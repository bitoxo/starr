//! The wishlist as the source of music: approved albums stand on it until
//! the music server has them, and how the files get there is the admin's
//! business. It is built in and talks to nothing: there is no address, no
//! credential and no request. Everything asked for is on the list already,
//! so there is nothing to write, nothing to stop and never a file or a
//! download to report; the music server's inventory alone decides when an
//! album has arrived.
//!
//! It is not in the adapter registry on purpose: nobody adds, checks,
//! pauses or assigns it like a service. Choosing it for music is all.

use std::collections::BTreeMap;
use std::future::ready;
use std::time::Duration;

use starr_core::adapters::{
    AdapterDescriptor, AdapterError, Budgets, Capability, IdentityRule, Listing, Probe,
    ProbeReport, RateLimit, SecretClass, Version,
};
use starr_core::categories::WISHLIST;
use starr_core::source::{
    AddOutcome, AddRequest, Files, LibraryItem, Lookup, MonitorScope, NaturalKey, Progress,
    QualityProfile, RootFolder, Source, UnitId, UnitMonitoring, UnitProgress, WriteReport,
};
use uuid::Uuid;

const DESCRIPTOR: AdapterDescriptor = AdapterDescriptor {
    type_id: WISHLIST,
    display_name: "Wishlist",
    capabilities: &[Capability::Requests],
    min_version: Version::new(1, 0, 0, 0),
    // Never used: there is nothing to ask.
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

/// The wishlist as seen for one artist.
pub(crate) struct Wishlist {
    /// The artist's albums by release group, with the tracks each should
    /// have (`None`: the catalog did not say).
    albums: BTreeMap<Uuid, Option<u32>>,
}

impl Wishlist {
    pub(crate) const fn new(albums: BTreeMap<Uuid, Option<u32>>) -> Self {
        Self { albums }
    }

    fn item(&self, key: NaturalKey) -> LibraryItem {
        LibraryItem {
            remote_id: key.to_string(),
            key,
            title: String::new(),
            monitored: true,
            quality_profile_id: 0,
            root_folder_path: None,
            units: self
                .albums
                .keys()
                .map(|rg| UnitMonitoring {
                    unit: UnitId::ReleaseGroup(*rg),
                    monitored: true,
                })
                .collect(),
        }
    }

    fn unchanged(&self, key: NaturalKey) -> WriteReport {
        WriteReport {
            item: self.item(key),
            written: false,
            deviations: Vec::new(),
        }
    }
}

const fn complete<T>(items: Vec<T>) -> Listing<T> {
    Listing {
        items,
        complete: true,
    }
}

impl Probe for Wishlist {
    fn descriptor(&self) -> &'static AdapterDescriptor {
        &DESCRIPTOR
    }

    fn probe(&self) -> impl Future<Output = Result<ProbeReport, AdapterError>> {
        ready(Ok(ProbeReport {
            version: DESCRIPTOR.min_version,
        }))
    }
}

impl Source for Wishlist {
    fn quality_profiles(
        &self,
    ) -> impl Future<Output = Result<Listing<QualityProfile>, AdapterError>> {
        ready(Ok(complete(Vec::new())))
    }

    fn root_folders(&self) -> impl Future<Output = Result<Listing<RootFolder>, AdapterError>> {
        ready(Ok(complete(Vec::new())))
    }

    fn lookup(&self, key: NaturalKey) -> impl Future<Output = Result<Lookup, AdapterError>> {
        ready(Ok(Lookup::InLibrary(self.item(key))))
    }

    fn add(&self, request: &AddRequest) -> impl Future<Output = Result<AddOutcome, AdapterError>> {
        ready(Ok(AddOutcome::AlreadyExists(self.item(request.key))))
    }

    fn extend_monitoring(
        &self,
        key: NaturalKey,
        _scope: &MonitorScope,
        _search: bool,
    ) -> impl Future<Output = Result<WriteReport, AdapterError>> {
        ready(Ok(self.unchanged(key)))
    }

    fn stop_monitoring(
        &self,
        key: NaturalKey,
        _scope: &MonitorScope,
    ) -> impl Future<Output = Result<WriteReport, AdapterError>> {
        ready(Ok(self.unchanged(key)))
    }

    fn progress(&self, key: NaturalKey) -> impl Future<Output = Result<Progress, AdapterError>> {
        let files = self
            .albums
            .iter()
            .map(|(rg, tracks)| UnitProgress {
                unit: UnitId::ReleaseGroup(*rg),
                monitored: true,
                // Unknown: whatever the music server lists is the album.
                expected: tracks.filter(|n| *n > 0).unwrap_or(1),
                expected_with_file: 0,
                with_file: 0,
            })
            .collect();
        ready(Ok(Progress {
            item: self.item(key),
            files: Files::Units(complete(files)),
            queue: complete(Vec::new()),
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn everything_stands_on_it_and_nothing_is_ever_there() {
        let album = Uuid::from_u128(1);
        let undated = Uuid::from_u128(2);
        let key = NaturalKey::MbArtist(Uuid::from_u128(9));
        let list = Wishlist::new(BTreeMap::from([(album, Some(12)), (undated, None)]));
        assert!(list.probe().await.is_ok());
        let Ok(Lookup::InLibrary(item)) = list.lookup(key).await else {
            panic!("always on the list");
        };
        assert!(item.unit_monitored(UnitId::ReleaseGroup(album)));
        let scope = MonitorScope::Units([UnitId::ReleaseGroup(album)].into());
        for report in [
            list.extend_monitoring(key, &scope, true).await,
            list.stop_monitoring(key, &scope).await,
        ] {
            let report = report.unwrap();
            assert!(!report.written && report.deviations.is_empty());
        }
        let progress = list.progress(key).await.unwrap();
        assert_eq!(progress.queue.items, []);
        let Files::Units(files) = progress.files else {
            panic!("albums are units");
        };
        assert_eq!(
            files
                .items
                .iter()
                .map(|u| (u.expected, u.with_file))
                .collect::<Vec<_>>(),
            [(12, 0), (1, 0)]
        );
    }

    /// Nobody adds it like a service.
    #[test]
    fn it_is_not_in_the_registry() {
        assert!(crate::adapters::descriptor(WISHLIST).is_none());
    }
}
