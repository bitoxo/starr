//! Audiobookshelf's [`Accounts`], **read half only**: users are listed
//! (`GET /api/users`) and read one by one (`GET /api/users/{id}`); every
//! write method refuses at once with [`AdapterError::Rejected`] and sends
//! nothing. Writes follow in a later release.
//!
//! User objects carry each user's non-expiring legacy token: only the
//! fields below are decoded, and a body that does not parse is reported by
//! its error position only, never quoted.
//!
//! Reading rules (`capabilities.md`, "Audiobookshelf" › Users):
//! - the listing is an object `{users: [...]}`; it is complete only when
//!   every entry has an ID and a username, no ID repeats and the key's own
//!   user is among them; entries without ID or username are left out;
//! - `admin` and `root` are privileged; a type Starr does not know (or
//!   none) counts as privileged too (the safe side). The API key's own user
//!   (Starr's service user) always counts as privileged;
//! - `isActive` is the enabled flag; Audiobookshelf has no lockout after
//!   failed logins (its login limit is per IP);
//! - library grant: every library with `accessAllLibraries`, otherwise
//!   exactly `librariesAccessible`.

use std::collections::HashSet;
use std::future::Future;

use secrecy::SecretString;
use serde::Deserialize;
use starr_core::accounts::{
    AccountRules, Accounts, CreateOutcome, DeletePlan, DisableMode, LibraryGrant, NameMatching,
    NewAccount, NonEmpty, RemoteAccount, VisibilityGranularity,
};
use starr_core::adapters::{AdapterError, Listing};
use starr_core::library::encode_component;

use crate::Audiobookshelf;

/// What Audiobookshelf's accounts can do (`capabilities.md`, verified
/// on 2.38.0). Starr does not write them yet ([`READ_ONLY`]).
pub const ACCOUNT_RULES: AccountRules = AccountRules {
    disable: DisableMode::Flag,
    delete: true,
    visibility: VisibilityGranularity::PerLibrary,
    username_matching: NameMatching::CaseSensitiveCreate,
    // A password change ends only refresh sessions: access and legacy
    // tokens stay valid.
    password_change_signs_out: false,
};

/// Why every write is refused in this release.
pub const READ_ONLY: &str =
    "accounts on Audiobookshelf are read-only in this Starr release; nothing was sent";

/// Largest `GET /api/users` answer read (all users, unpaged).
const MAX_USERS_BODY: usize = 32 * 1024 * 1024;

/// The part of a user object Starr reads; the rest (its legacy token
/// among it) is never decoded.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct WireUser {
    #[serde(default)]
    id: Option<String>,
    #[serde(default)]
    username: Option<String>,
    #[serde(rename = "type", default)]
    kind: Option<String>,
    /// Missing reads as inactive (the create default).
    #[serde(default)]
    is_active: bool,
    #[serde(default)]
    permissions: WirePermissions,
    #[serde(default)]
    libraries_accessible: Vec<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct WirePermissions {
    /// Missing reads as "only the listed libraries" (never more than
    /// Audiobookshelf says).
    #[serde(default)]
    access_all_libraries: bool,
}

#[derive(Debug, Deserialize)]
struct WireUsers {
    users: Vec<WireUser>,
}

/// The key's user, for its ID only.
#[derive(Debug, Deserialize)]
struct WireMe {
    #[serde(default)]
    id: Option<String>,
}

/// The users of an instance and which of them Starr's API key acts as.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccountListing {
    pub accounts: Listing<RemoteAccount>,
    /// The remote ID of the API key's own user (Starr's service user);
    /// `None` if `GET /api/me` named none.
    pub service_user: Option<String>,
}

/// The account of `user`; `None` without an ID or a username. The key's
/// own user (`service_user`) is always privileged.
fn remote(user: WireUser, service_user: Option<&str>) -> Option<RemoteAccount> {
    let id = user.id.filter(|i| !i.trim().is_empty())?;
    let username = user.username.filter(|n| !n.trim().is_empty())?;
    let ordinary = matches!(user.kind.as_deref(), Some("user" | "guest"));
    let privileged = !ordinary || service_user == Some(id.as_str());
    let libraries = if user.permissions.access_all_libraries {
        LibraryGrant::All
    } else {
        LibraryGrant::Only(user.libraries_accessible)
    };
    Some(RemoteAccount {
        remote_id: id,
        username,
        enabled: user.is_active,
        privileged,
        locked_by_service: false,
        libraries,
    })
}

fn user_path(remote_id: &str) -> String {
    format!("api/users/{}", encode_component(remote_id))
}

/// Every write: refused at once, nothing sent.
fn refused<T>() -> std::future::Ready<Result<T, AdapterError>> {
    std::future::ready(Err(AdapterError::Rejected(READ_ONLY.to_owned())))
}

impl Audiobookshelf {
    /// The remote ID of the API key's own user.
    async fn service_user(&self) -> Result<Option<String>, AdapterError> {
        let me: WireMe = self.get_quiet("api/me", true).await?;
        Ok(me.id.filter(|i| !i.trim().is_empty()))
    }

    /// Every user with completeness evidence, and which one is Starr's own.
    pub async fn account_listing(&self) -> Result<AccountListing, AdapterError> {
        let service_user = self.service_user().await?;
        let listed: WireUsers = self.get_quiet_limited("api/users", MAX_USERS_BODY).await?;
        let mut complete = true;
        let mut seen = HashSet::new();
        let mut items = Vec::with_capacity(listed.users.len());
        for user in listed.users {
            let Some(account) = remote(user, service_user.as_deref()) else {
                complete = false;
                continue;
            };
            if !seen.insert(account.remote_id.clone()) {
                complete = false;
                continue;
            }
            items.push(account);
        }
        // The key's own user is in every real listing: without it the
        // reply is provably short (a proxy, a filter).
        if let Some(me) = &service_user
            && !seen.contains(me)
        {
            complete = false;
        }
        Ok(AccountListing {
            accounts: Listing { items, complete },
            service_user,
        })
    }
}

impl Accounts for Audiobookshelf {
    fn account_rules(&self) -> &'static AccountRules {
        &ACCOUNT_RULES
    }

    async fn accounts(&self) -> Result<Listing<RemoteAccount>, AdapterError> {
        Ok(self.account_listing().await?.accounts)
    }

    async fn account(&self, remote_id: &str) -> Result<RemoteAccount, AdapterError> {
        let service_user = self.service_user().await?;
        let user: WireUser = self.get_quiet(&user_path(remote_id), true).await?;
        if user.id.as_deref() != Some(remote_id) {
            return Err(AdapterError::Unknown(
                "the service answered with another account".to_owned(),
            ));
        }
        remote(user, service_user.as_deref()).ok_or_else(|| {
            AdapterError::Unknown("the account has no readable name there".to_owned())
        })
    }

    fn create_account(
        &self,
        _new: &NewAccount<'_>,
    ) -> impl Future<Output = Result<CreateOutcome, AdapterError>> + Send {
        refused()
    }

    fn set_enabled(
        &self,
        _remote_id: &str,
        _enabled: bool,
    ) -> impl Future<Output = Result<RemoteAccount, AdapterError>> + Send {
        refused()
    }

    fn set_libraries(
        &self,
        _remote_id: &str,
        _libraries: &NonEmpty<String>,
    ) -> impl Future<Output = Result<RemoteAccount, AdapterError>> + Send {
        refused()
    }

    fn set_password(
        &self,
        _remote_id: &str,
        _password: &SecretString,
    ) -> impl Future<Output = Result<(), AdapterError>> + Send {
        refused()
    }

    fn delete_account(
        &self,
        _remote_id: &str,
        _plan: &DeletePlan,
    ) -> impl Future<Output = Result<(), AdapterError>> + Send {
        refused()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn user(value: serde_json::Value) -> WireUser {
        serde_json::from_value(value).unwrap()
    }

    #[test]
    fn only_user_and_guest_are_unprivileged() {
        for (kind, privileged) in [
            (serde_json::json!("user"), false),
            (serde_json::json!("guest"), false),
            (serde_json::json!("admin"), true),
            (serde_json::json!("root"), true),
            (serde_json::json!("superuser"), true),
            (serde_json::Value::Null, true),
        ] {
            let account = remote(
                user(serde_json::json!({"id": "u1", "username": "x", "type": kind.clone()})),
                None,
            )
            .unwrap();
            assert_eq!(account.privileged, privileged, "{kind}");
        }
    }

    #[test]
    fn the_key_user_is_privileged_whatever_its_type() {
        let raw = serde_json::json!({"id": "me", "username": "starr", "type": "user"});
        assert!(remote(user(raw.clone()), Some("me")).unwrap().privileged);
        assert!(!remote(user(raw), Some("other")).unwrap().privileged);
    }

    #[test]
    fn accounts_without_id_or_name_are_not_read() {
        for raw in [
            serde_json::json!({"username": "x", "type": "user"}),
            serde_json::json!({"id": "", "username": "x", "type": "user"}),
            serde_json::json!({"id": "u1", "type": "user"}),
            serde_json::json!({"id": "u1", "username": "  ", "type": "user"}),
        ] {
            assert_eq!(remote(user(raw.clone()), None), None, "{raw}");
        }
    }
}
