//! One writes model for every service: what Starr writes there, whether
//! that is on, and what waits for an admin. Derived from what the source
//! pause, the account writes and the Inbox already store; the waiting
//! counts come from the same queries as the Inbox, so they never disagree.

use std::collections::{HashMap, HashSet};

use chrono::{DateTime, Utc};
use serde::Serialize;
use starr_core::adapters::Capability;
use starr_core::categories::RoleKind;
use starr_core::jobs::Trigger;
use starr_core::members::Category;
use starr_core::provisioning::WritesMode;
use starr_db::services::ServiceInstance;
use starr_worker::adapters;
use utoipa::ToSchema;

use super::error::ApiError;
use crate::AppState;

/// What Starr writes to a service.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum WritesKind {
    /// Adding, monitoring and searching at a source (Radarr, Sonarr, …).
    Source,
    /// Member accounts in a media server (Jellyfin, Emby, Navidrome), also
    /// while no category watches in it (then nothing is planned there).
    Accounts,
    /// Nothing: Starr only reads (TMDB, `MusicBrainz`, `StashDB`).
    #[default]
    None,
}

/// Whether the writes go out.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum WritesState {
    /// Media servers until an admin goes live with the plan in view:
    /// plans are shown, nothing is written.
    PlanOnly,
    /// Writes go out.
    Live,
    /// Paused by an admin or by Starr: nothing is written, what would go
    /// out waits.
    Paused,
}

/// Why something waits for an admin.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum WaitingReason {
    /// Sources (and Audiobookshelf's podcasts): approved titles and stops
    /// held while the writes are paused (`count`: titles and stops, as the
    /// Inbox's held item lists them).
    Held,
    /// Media servers: a live plan waits for an admin's approval (more
    /// destructive steps than the cap, or no recent live run). `count`
    /// adds the failed writes too: one per Inbox item.
    PlanHeld,
    /// Media servers: account writes failed (`count`: one per Inbox item).
    WriteFailed,
}

/// What waits for an admin.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct WritesWaiting {
    /// Always more than 0.
    pub count: u32,
    pub reason: WaitingReason,
}

/// The playlists Starr keeps for members' mixes on a service.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PlaylistWrites {
    /// None is written or removed; what would go out waits. While `state`
    /// is `planOnly` they are paused and resumed on their own (`PUT
    /// /api/v1/services/{id}/writes-paused`), else with the account writes.
    pub paused: bool,
    /// How many wait; 0 unless `paused`.
    pub waiting: u32,
}

/// The podcasts Audiobookshelf adds and stops for members' requests, like a
/// source.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PodcastWrites {
    /// None is added or stopped; approved ones wait as held (counted in
    /// `waiting`).
    /// While `state` is `planOnly` they are paused and resumed on their own
    /// (`PUT /api/v1/services/{id}/writes-paused`), else with the account
    /// writes.
    pub paused: bool,
}

/// The writes of one service, in one shape for every kind.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ServiceWrites {
    pub kind: WritesKind,
    /// Absent for `none`. Sources are `live` or `paused`.
    pub state: Option<WritesState>,
    /// Absent while nothing waits.
    pub waiting: Option<WritesWaiting>,
    /// Absent unless somebody has mixes there or they are paused.
    pub playlists: Option<PlaylistWrites>,
    /// Media servers that are a podcast source too (Audiobookshelf).
    pub podcasts: Option<PodcastWrites>,
    /// Since when the writes, or only the playlists or podcasts, are
    /// paused; absent unless one of them is.
    pub paused_at: Option<DateTime<Utc>>,
    /// The admin who paused them; absent like `pausedAt`, and when Starr
    /// paused them itself (`automatic`).
    pub paused_by: Option<String>,
    /// Starr paused them by itself: an active admin has no two-step
    /// verification.
    pub automatic: bool,
}

/// What the writes of one service are derived from.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct WritesFacts<'a> {
    pub kind: WritesKind,
    pub paused_at: Option<DateTime<Utc>>,
    pub paused_by: Option<&'a str>,
    /// Media servers: the account writes were switched live once.
    pub accounts_live: bool,
    /// Sources (Audiobookshelf too): titles and stops held there.
    pub held: u32,
    /// Media servers: a live plan waits for approval.
    pub plan_held: bool,
    /// Media servers: failed account writes.
    pub failed: u32,
    /// What Starr writes there besides accounts.
    pub besides: Besides,
    /// Playlists to write or remove there; `None` if nobody has mixes.
    pub playlists: Option<u32>,
}

/// What Starr writes to a media server besides its accounts.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum Besides {
    #[default]
    Nothing,
    /// The playlists of members' mixes (adapters that keep playlists).
    Playlists,
    /// Podcasts: Audiobookshelf as the podcasts' source, or paused as one.
    Podcasts,
}

/// The admin who paused, unless Starr did it itself (then `automatic`).
pub(crate) fn paused_by_admin(by: Option<&str>) -> (Option<String>, bool) {
    let automatic = by == Some(starr_worker::provisioning::AUTO_PAUSE_BY);
    (by.filter(|_| !automatic).map(str::to_owned), automatic)
}

/// What Starr writes to services of `adapter_type`. Audiobookshelf is a
/// podcast source as well, but its account writes (plan, live, failures)
/// are what its writes state shows; a pause holds both, and while they were
/// never live it holds only the podcasts (`podcasts`).
pub(crate) fn kind_of(adapter_type: &str) -> WritesKind {
    if adapters::has_accounts(adapter_type) {
        WritesKind::Accounts
    } else if is_source(adapter_type) {
        WritesKind::Source
    } else {
        WritesKind::None
    }
}

/// Whether services of `adapter_type` take requests (add and monitor),
/// whatever else they do.
pub(crate) fn is_source(adapter_type: &str) -> bool {
    adapters::descriptor(adapter_type)
        .is_some_and(|d| d.capabilities.contains(&Capability::Requests))
}

/// The writes of one service from its facts.
pub(crate) fn derive(facts: &WritesFacts<'_>) -> ServiceWrites {
    let kind = facts.kind;
    let paused = facts.paused_at.is_some();
    let (state, waiting) = match kind {
        WritesKind::None => (None, None),
        WritesKind::Source => {
            let state = if paused {
                WritesState::Paused
            } else {
                WritesState::Live
            };
            let waiting = (paused && facts.held > 0).then_some(WritesWaiting {
                count: facts.held,
                reason: WaitingReason::Held,
            });
            (Some(state), waiting)
        }
        WritesKind::Accounts => {
            let state = match (facts.accounts_live, paused) {
                (false, _) => WritesState::PlanOnly,
                (true, true) => WritesState::Paused,
                (true, false) => WritesState::Live,
            };
            // Audiobookshelf's podcasts held by the shared pause count too.
            let held = if paused { facts.held } else { 0 };
            let count = u32::from(facts.plan_held)
                .saturating_add(facts.failed)
                .saturating_add(held);
            let reason = if facts.plan_held {
                WaitingReason::PlanHeld
            } else if facts.failed > 0 {
                WaitingReason::WriteFailed
            } else {
                WaitingReason::Held
            };
            (
                Some(state),
                (count > 0).then_some(WritesWaiting { count, reason }),
            )
        }
    };
    let pausable = facts.playlists.is_some() || (facts.besides == Besides::Playlists && paused);
    let playlists = pausable.then(|| PlaylistWrites {
        paused,
        waiting: facts.playlists.filter(|_| paused).unwrap_or(0),
    });
    let podcasts = (kind == WritesKind::Accounts && facts.besides == Besides::Podcasts)
        .then_some(PodcastWrites { paused });
    let is_paused = state == Some(WritesState::Paused)
        || playlists.is_some_and(|playlists| playlists.paused)
        || podcasts.is_some_and(|podcasts| podcasts.paused);
    let (paused_by, automatic) = if is_paused {
        paused_by_admin(facts.paused_by)
    } else {
        (None, false)
    };
    ServiceWrites {
        kind,
        state,
        waiting,
        playlists,
        podcasts,
        paused_at: facts.paused_at.filter(|_| is_paused),
        paused_by,
        automatic,
    }
}

/// What account provisioning holds back per media server, read once for
/// a list of services from the Inbox's own sources: held plans of the
/// instances a category watches in, and failed writes.
#[derive(Debug, Default)]
pub(crate) struct AccountsWaiting {
    plan_held: HashSet<i64>,
    failed: HashMap<i64, u32>,
}

impl AccountsWaiting {
    /// Read only for the media servers among `services`.
    pub(crate) async fn load(
        state: &AppState,
        services: &[ServiceInstance],
    ) -> Result<Self, ApiError> {
        let wanted: HashSet<i64> = services
            .iter()
            .filter(|s| kind_of(&s.adapter_type) == WritesKind::Accounts)
            .map(|s| s.id)
            .collect();
        if wanted.is_empty() {
            return Ok(Self::default());
        }
        let mut plan_held = HashSet::new();
        for (id, ..) in starr_worker::provisioning::account_instances(&state.db).await? {
            if wanted.contains(&id) && super::account_writes::plan_held(state, id).await? {
                plan_held.insert(id);
            }
        }
        let mut failed = HashMap::new();
        for f in state.db.account_write_failures().await? {
            if wanted.contains(&f.service_id) {
                *failed.entry(f.service_id).or_insert(0u32) += 1;
            }
        }
        Ok(Self { plan_held, failed })
    }
}

/// The writes of service `s`; `accounts` from [`AccountsWaiting::load`].
pub(crate) async fn writes_of(
    state: &AppState,
    s: &ServiceInstance,
    accounts: &AccountsWaiting,
) -> Result<ServiceWrites, ApiError> {
    let kind = kind_of(&s.adapter_type);
    let mut facts = WritesFacts {
        kind,
        paused_at: s.writes_paused_at,
        paused_by: s.writes_paused_by.as_deref(),
        ..WritesFacts::default()
    };
    match kind {
        WritesKind::Source if s.writes_paused_at.is_some() => {
            let held = state.db.held_at(s.id, 0).await?;
            facts.held = held.total.saturating_add(held.stops);
        }
        WritesKind::Accounts => {
            facts.accounts_live = state
                .db
                .account_writes(s.id)
                .await?
                .is_some_and(|w| w.mode() != WritesMode::PlanOnly);
            facts.plan_held = accounts.plan_held.contains(&s.id);
            facts.failed = accounts.failed.get(&s.id).copied().unwrap_or(0);
            // A media server that is a source too (Audiobookshelf's
            // podcasts): what its pause holds.
            if sends_podcasts(state, s).await? {
                facts.besides = Besides::Podcasts;
                if s.writes_paused_at.is_some() {
                    let held = state.db.held_at(s.id, 0).await?;
                    facts.held = held.total.saturating_add(held.stops);
                }
            }
        }
        WritesKind::Source | WritesKind::None => {}
    }
    if adapters::has_playlists(&s.adapter_type) {
        facts.besides = Besides::Playlists;
        facts.playlists = state.db.playlists_to_write(s.id).await?;
    }
    Ok(derive(&facts))
}

/// Whether Starr adds podcasts to media server `s` (Audiobookshelf as the
/// podcasts' source), or holds them there: what its pause while account
/// writes were never live is about.
pub(crate) async fn sends_podcasts(
    state: &AppState,
    s: &ServiceInstance,
) -> Result<bool, ApiError> {
    if !is_source(&s.adapter_type) {
        return Ok(false);
    }
    if s.writes_paused_at.is_some() {
        return Ok(true);
    }
    let roles = state.db.list_roles(Some(Category::Podcasts)).await?;
    Ok(roles
        .iter()
        .any(|r| r.kind == RoleKind::Source && r.service_instance_id == s.id))
}

/// Writes to a service go out again: have the playlists that waited written
/// now.
pub(crate) async fn write_waiting_playlists(state: &AppState) -> Result<(), ApiError> {
    if state.db.has_due_playlists(state.clock.now()).await? {
        starr_worker::playlists::enqueue(&state.db, Trigger::Manual).await?;
        state.wake.notify_one();
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at() -> DateTime<Utc> {
        // 2026-12-06T10:00:00Z
        DateTime::from_timestamp(1_765_015_200, 0).unwrap_or_default()
    }

    fn facts(kind: WritesKind) -> WritesFacts<'static> {
        WritesFacts {
            kind,
            ..WritesFacts::default()
        }
    }

    #[test]
    fn read_only_services_have_no_writes() {
        let w = derive(&WritesFacts {
            // A stray pause on a read-only service means nothing.
            paused_at: Some(at()),
            paused_by: Some("root"),
            ..facts(WritesKind::None)
        });
        assert_eq!(
            w,
            ServiceWrites {
                kind: WritesKind::None,
                state: None,
                waiting: None,
                playlists: None,
                podcasts: None,
                paused_at: None,
                paused_by: None,
                automatic: false,
            }
        );
        assert_eq!(derive(&WritesFacts::default()).kind, WritesKind::None);
    }

    #[test]
    fn sources_are_on_or_paused_with_their_held_titles() {
        let on = derive(&facts(WritesKind::Source));
        assert_eq!(on.state, Some(WritesState::Live));
        assert_eq!(on.waiting, None);
        assert_eq!(on.paused_at, None);

        let paused = derive(&WritesFacts {
            paused_at: Some(at()),
            paused_by: Some("root"),
            ..facts(WritesKind::Source)
        });
        assert_eq!(paused.state, Some(WritesState::Paused));
        assert_eq!(paused.waiting, None, "nothing held");
        assert_eq!(paused.paused_at, Some(at()));
        assert_eq!(paused.paused_by.as_deref(), Some("root"));
        assert!(!paused.automatic);

        let held = derive(&WritesFacts {
            paused_at: Some(at()),
            paused_by: Some("root"),
            held: 3,
            ..facts(WritesKind::Source)
        });
        assert_eq!(
            held.waiting,
            Some(WritesWaiting {
                count: 3,
                reason: WaitingReason::Held
            })
        );
    }

    #[test]
    fn accounts_are_plan_only_until_live_and_then_on_or_paused() {
        let plan_only = derive(&facts(WritesKind::Accounts));
        assert_eq!(plan_only.state, Some(WritesState::PlanOnly));
        assert_eq!(plan_only.waiting, None);

        let live = derive(&WritesFacts {
            accounts_live: true,
            ..facts(WritesKind::Accounts)
        });
        assert_eq!(live.state, Some(WritesState::Live));

        let paused = derive(&WritesFacts {
            accounts_live: true,
            paused_at: Some(at()),
            paused_by: Some("root"),
            ..facts(WritesKind::Accounts)
        });
        assert_eq!(paused.state, Some(WritesState::Paused));
        assert_eq!(paused.paused_by.as_deref(), Some("root"));
        assert!(!paused.automatic);
    }

    #[test]
    fn starr_pausing_by_itself_is_automatic_without_an_admin() {
        let w = derive(&WritesFacts {
            accounts_live: true,
            paused_at: Some(at()),
            paused_by: Some(starr_worker::provisioning::AUTO_PAUSE_BY),
            ..facts(WritesKind::Accounts)
        });
        assert_eq!(w.state, Some(WritesState::Paused));
        assert!(w.automatic);
        assert_eq!(w.paused_by, None);
    }

    #[test]
    fn held_plans_and_failed_writes_wait_one_per_inbox_item() {
        let failed = derive(&WritesFacts {
            accounts_live: true,
            failed: 2,
            ..facts(WritesKind::Accounts)
        });
        assert_eq!(
            failed.waiting,
            Some(WritesWaiting {
                count: 2,
                reason: WaitingReason::WriteFailed
            })
        );
        let both = derive(&WritesFacts {
            accounts_live: true,
            plan_held: true,
            failed: 2,
            ..facts(WritesKind::Accounts)
        });
        assert_eq!(
            both.waiting,
            Some(WritesWaiting {
                count: 3,
                reason: WaitingReason::PlanHeld
            })
        );
    }

    #[test]
    fn podcasts_held_at_a_paused_audiobookshelf_wait_as_held() {
        // Audiobookshelf: account writes and podcast writes share the pause.
        let held = derive(&WritesFacts {
            accounts_live: true,
            paused_at: Some(at()),
            paused_by: Some("root"),
            held: 2,
            ..facts(WritesKind::Accounts)
        });
        assert_eq!(held.state, Some(WritesState::Paused));
        assert_eq!(
            held.waiting,
            Some(WritesWaiting {
                count: 2,
                reason: WaitingReason::Held
            })
        );
        assert_eq!(held.podcasts, None, "not a podcast source");
        // Still plan-only for accounts: the podcasts are paused on their
        // own, and wait all the same.
        let plan_only = derive(&WritesFacts {
            paused_at: Some(at()),
            paused_by: Some("root"),
            held: 1,
            besides: Besides::Podcasts,
            ..facts(WritesKind::Accounts)
        });
        assert_eq!(plan_only.state, Some(WritesState::PlanOnly));
        assert_eq!(plan_only.podcasts, Some(PodcastWrites { paused: true }));
        assert_eq!(
            plan_only.waiting.map(|w| w.reason),
            Some(WaitingReason::Held)
        );
        assert_eq!(plan_only.paused_at, Some(at()));
        assert_eq!(plan_only.paused_by.as_deref(), Some("root"));
        let going_out = derive(&WritesFacts {
            besides: Besides::Podcasts,
            ..facts(WritesKind::Accounts)
        });
        assert_eq!(going_out.podcasts, Some(PodcastWrites { paused: false }));
        assert_eq!(going_out.paused_at, None);
        // A held plan or failed write comes first; every item counts.
        let all = derive(&WritesFacts {
            accounts_live: true,
            paused_at: Some(at()),
            plan_held: true,
            failed: 1,
            held: 2,
            ..facts(WritesKind::Accounts)
        });
        assert_eq!(
            all.waiting,
            Some(WritesWaiting {
                count: 4,
                reason: WaitingReason::PlanHeld
            })
        );
        // Not paused: nothing held counts.
        let live = derive(&WritesFacts {
            accounts_live: true,
            held: 2,
            ..facts(WritesKind::Accounts)
        });
        assert_eq!(live.waiting, None);
    }

    /// Paused or not × account writes live or not × mixes there or not.
    #[test]
    fn playlists_are_paused_on_their_own_only_while_accounts_are_plan_only() {
        for accounts_live in [false, true] {
            for paused in [false, true] {
                for open in [None, Some(0), Some(2)] {
                    let w = derive(&WritesFacts {
                        accounts_live,
                        paused_at: paused.then(at),
                        paused_by: paused.then_some("root"),
                        besides: Besides::Playlists,
                        playlists: open,
                        ..facts(WritesKind::Accounts)
                    });
                    let expected = match (accounts_live, paused) {
                        (false, _) => WritesState::PlanOnly,
                        (true, true) => WritesState::Paused,
                        (true, false) => WritesState::Live,
                    };
                    assert_eq!(w.state, Some(expected));
                    assert_eq!(w.waiting, None, "nothing for an admin to decide");
                    assert_eq!(w.paused_at.is_some(), paused);
                    assert_eq!(w.paused_by.is_some(), paused);
                    let playlists = (open.is_some() || paused).then(|| PlaylistWrites {
                        paused,
                        waiting: if paused { open.unwrap_or(0) } else { 0 },
                    });
                    assert_eq!(w.playlists, playlists);
                }
            }
        }
    }

    #[test]
    fn source_and_account_types_are_told_apart() {
        assert_eq!(kind_of("radarr"), WritesKind::Source);
        assert_eq!(kind_of("lidarr"), WritesKind::Source);
        assert_eq!(kind_of("jellyfin"), WritesKind::Accounts);
        assert_eq!(kind_of("navidrome"), WritesKind::Accounts);
        assert_eq!(kind_of("audiobookshelf"), WritesKind::Accounts);
        assert_eq!(kind_of("tmdb"), WritesKind::None);
        assert_eq!(kind_of("musicbrainz"), WritesKind::None);
        assert_eq!(kind_of("stashdb"), WritesKind::None);
    }
}
