//! Audiobookshelf's [`Accounts`]: users through the API key of Starr's
//! dedicated admin user. Evidence: `docs/concept/capabilities.md`,
//! "Audiobookshelf" › Users (verified on 2.38.0 in a disposable container),
//! recorded answers in `fixtures/2.38.0/recorded/`.
//!
//! User objects carry each user's non-expiring legacy token: only the
//! fields below are decoded, a body that does not parse is reported by its
//! error position only, never quoted, and no reply body is logged.
//!
//! Reading rules:
//! - the listing is an object `{users: [...]}`; it is complete only when
//!   every entry has an ID and a username, no ID repeats and the key's own
//!   user is among them; entries without ID or username are left out;
//! - `admin` and `root` are privileged; a type Starr does not know (or
//!   none) counts as privileged too (the safe side). The API key's own user
//!   (Starr's service user) always counts as privileged;
//! - `isActive` is the enabled flag. Audiobookshelf has no lockout after
//!   failed logins (its login limit is per IP), and its `isLocked` field is
//!   no lock: nothing sets or checks it (2.38.0), so it is not read;
//! - library grant: every library with `accessAllLibraries`, otherwise
//!   exactly `librariesAccessible`.
//!
//! Requests sent (and nothing else):
//! - `GET /api/me`, `GET /api/users`, `GET /api/users/{id}`,
//!   `GET /api/libraries`;
//! - `POST /api/users {username, password, type: "user", isActive: false,
//!   permissions: {accessAllLibraries: false, librariesAccessible}}`
//!   (create, serialized per instance, after a name check ignoring case:
//!   Audiobookshelf creates `alice` next to `ALICE` and twins under
//!   concurrency), then `PATCH {isActive: true}`;
//! - `PATCH /api/users/{id}` with exactly one of `{isActive}`,
//!   `{permissions: {accessAllLibraries: false, librariesAccessible}}` (the
//!   list only lands inside `permissions`; outside it Audiobookshelf answers
//!   200 and changes nothing) or `{password}` (never empty: an empty one is
//!   silently ignored). `PATCH` merges per field, so every other right the
//!   operator set (explicit content, downloads, tags, the OIDC link) stays;
//! - `DELETE /api/users/{id}` (only with a `DeletePlan` for that account).
//!
//! Every write reads the user first and refuses a privileged one (admins,
//! root, Starr's own user) before writing anything, and reads back
//! afterwards. A password cannot be read back (no field shows it); the
//! read-back only shows the account is still there and still no admin.

use std::cmp::Ordering;
use std::collections::{BTreeSet, HashSet};

use secrecy::{ExposeSecret, SecretString};
use serde::Deserialize;
use serde_json::{Value, json};
use starr_core::accounts::{
    AccountRules, Accounts, CreateOutcome, DeletePlan, DisableMode, LibraryGrant, NameMatching,
    NewAccount, NonEmpty, RemoteAccount, VisibilityGranularity,
};
use starr_core::adapters::{AdapterError, Listing};
use starr_core::library::encode_component;

use crate::{Audiobookshelf, Libraries};

/// What Audiobookshelf's accounts can do (`capabilities.md`, verified
/// on 2.38.0).
pub const ACCOUNT_RULES: AccountRules = AccountRules {
    disable: DisableMode::Flag,
    delete: true,
    visibility: VisibilityGranularity::PerLibrary,
    username_matching: NameMatching::CaseSensitiveCreate,
    // A password change ends only refresh sessions: access and legacy
    // tokens stay valid.
    password_change_signs_out: false,
};

/// Serializes creates per instance (concurrent creates of one name make
/// real twins: Audiobookshelf checks names in app code only).
const CREATE_LOCK: &str = "accounts.create";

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
    /// Milliseconds since the epoch; for "oldest twin wins". Any other
    /// shape reads as unknown.
    #[serde(default)]
    created_at: Option<Value>,
}

impl WireUser {
    fn created(&self) -> Option<i64> {
        self.created_at.as_ref().and_then(Value::as_i64)
    }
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

/// The create answer: `{user: {...}}`.
#[derive(Debug, Deserialize)]
struct Created {
    #[serde(default)]
    user: Option<WireUser>,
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
fn remote(user: &WireUser, service_user: Option<&str>) -> Option<RemoteAccount> {
    let id = user.id.as_deref().filter(|i| !i.trim().is_empty())?;
    let username = user.username.as_deref().filter(|n| !n.trim().is_empty())?;
    let ordinary = matches!(user.kind.as_deref(), Some("user" | "guest"));
    let privileged = !ordinary || service_user == Some(id);
    let libraries = if user.permissions.access_all_libraries {
        LibraryGrant::All
    } else {
        LibraryGrant::Only(user.libraries_accessible.clone())
    };
    Some(RemoteAccount {
        remote_id: id.to_owned(),
        username: username.to_owned(),
        enabled: user.is_active,
        privileged,
        locked_by_service: false,
        libraries,
    })
}

fn user_path(remote_id: &str) -> String {
    format!("api/users/{}", encode_component(remote_id))
}

fn same_name(a: &str, b: &str) -> bool {
    a.trim().to_lowercase() == b.trim().to_lowercase()
}

fn read_back_differs(what: &str) -> AdapterError {
    AdapterError::Unknown(format!(
        "read-back after the write shows {what} not as written; the service did not apply it"
    ))
}

fn refuse_empty(password: &SecretString) -> Result<(), AdapterError> {
    if password.expose_secret().is_empty() {
        return Err(AdapterError::Rejected(
            "an empty password is never written (Audiobookshelf would ignore it)".to_owned(),
        ));
    }
    Ok(())
}

/// Whether `account` sees exactly `wanted` (in any order).
fn grants(account: &RemoteAccount, wanted: &[String]) -> bool {
    match &account.libraries {
        LibraryGrant::All => false,
        LibraryGrant::Only(ids) => {
            ids.iter().collect::<BTreeSet<_>>() == wanted.iter().collect::<BTreeSet<_>>()
        }
    }
}

/// Oldest first; an undated user only after every dated one.
fn by_age(a: &WireUser, b: &WireUser) -> Ordering {
    match (a.created(), b.created()) {
        (Some(x), Some(y)) => x.cmp(&y),
        (Some(_), None) => Ordering::Less,
        (None, Some(_)) => Ordering::Greater,
        (None, None) => Ordering::Equal,
    }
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
        for user in &listed.users {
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

    /// The account `remote_id` as the service shows it now.
    async fn fetch(&self, remote_id: &str) -> Result<RemoteAccount, AdapterError> {
        let service_user = self.service_user().await?;
        let user: WireUser = self.get_quiet(&user_path(remote_id), true).await?;
        if user.id.as_deref() != Some(remote_id) {
            return Err(AdapterError::Unknown(
                "the service answered with another account".to_owned(),
            ));
        }
        remote(&user, service_user.as_deref()).ok_or_else(|| {
            AdapterError::Unknown("the account has no readable name there".to_owned())
        })
    }

    /// Read the account to write; a privileged one (admin, root, Starr's
    /// own user) is refused.
    async fn fetch_writable(&self, remote_id: &str) -> Result<RemoteAccount, AdapterError> {
        let account = self.fetch(remote_id).await?;
        if account.privileged {
            return Err(AdapterError::Rejected(
                "the account is an administrator in the service (or Starr's own); Starr never touches it"
                    .to_owned(),
            ));
        }
        Ok(account)
    }

    /// `PATCH` one change, then read back: still there, still no admin.
    async fn patch(
        &self,
        remote_id: &str,
        body: &Value,
        sensitive: bool,
    ) -> Result<RemoteAccount, AdapterError> {
        self.client
            .patch_json_sensitive(&user_path(remote_id), body, sensitive)
            .await?;
        let after = self.fetch(remote_id).await?;
        if after.privileged {
            return Err(read_back_differs("the account's rights"));
        }
        Ok(after)
    }

    /// `wanted` without duplicates, every ID listed by the service (it
    /// accepts unknown ones silently); an unlisted one is refused.
    async fn checked_libraries(
        &self,
        wanted: &NonEmpty<String>,
    ) -> Result<Vec<String>, AdapterError> {
        let listed: Libraries = self.client.get_json("api/libraries").await?;
        let known: HashSet<&str> = listed.libraries.iter().map(|l| l.id.as_str()).collect();
        let mut out: Vec<String> = Vec::with_capacity(wanted.as_slice().len());
        for id in wanted.as_slice() {
            if !known.contains(id.as_str()) {
                return Err(AdapterError::Rejected(format!(
                    "library {id:?} is not listed by the service (renamed or removed?)"
                )));
            }
            if !out.contains(id) {
                out.push(id.clone());
            }
        }
        Ok(out)
    }

    /// The users named `name` ignoring case, oldest first.
    async fn named(&self, name: &str) -> Result<Vec<WireUser>, AdapterError> {
        let listed: WireUsers = self.get_quiet_limited("api/users", MAX_USERS_BODY).await?;
        let mut found: Vec<WireUser> = listed
            .users
            .into_iter()
            .filter(|u| u.id.as_deref().is_some_and(|i| !i.trim().is_empty()))
            .filter(|u| u.username.as_deref().is_some_and(|n| same_name(n, name)))
            .collect();
        found.sort_by(by_age);
        Ok(found)
    }

    /// A create whose answer names no account: the newest dated account of
    /// the name is Starr's (the name was free under the lock). It is
    /// inactive as created, so nobody logs in with it until Starr finished
    /// it. Without one, the create did not land.
    async fn recover_create(
        &self,
        username: &str,
        error: AdapterError,
    ) -> Result<CreateOutcome, AdapterError> {
        let found = self.named(username).await.unwrap_or_default();
        let newest = found
            .iter()
            .filter_map(|u| Some((u.created()?, u.id.as_ref()?)))
            .max_by_key(|(created, _)| *created)
            .map(|(_, id)| id.clone());
        match newest {
            Some(remote_id) => Ok(CreateOutcome::Unfinished { remote_id, error }),
            None => Err(error),
        }
    }

    /// The rest of a create: read back as created (inactive, exactly the
    /// libraries), twins (the oldest account of the name wins; Starr's
    /// younger twin stays inactive), then active.
    async fn finish_create(
        &self,
        new: &NewAccount<'_>,
        remote_id: &str,
        libraries: &[String],
    ) -> Result<CreateOutcome, AdapterError> {
        let created = self.fetch(remote_id).await?;
        if created.privileged || created.enabled || !grants(&created, libraries) {
            return Err(read_back_differs("the new account"));
        }
        let twins = self.named(new.username).await?;
        let mine = twins
            .iter()
            .find(|t| t.id.as_deref() == Some(remote_id))
            .and_then(WireUser::created);
        let older = twins.iter().find(|t| {
            t.id.as_deref() != Some(remote_id)
                && match (t.created(), mine) {
                    (Some(theirs), Some(mine)) => theirs <= mine,
                    // Not comparable: counts as older.
                    _ => true,
                }
        });
        if let Some(oldest) = older.and_then(|t| t.id.clone()) {
            return Ok(CreateOutcome::NameTaken { remote_id: oldest });
        }
        let account = self
            .patch(remote_id, &json!({ "isActive": true }), false)
            .await?;
        if !account.enabled {
            return Err(read_back_differs("the new account as active"));
        }
        if !grants(&account, libraries) {
            return Err(read_back_differs("the new account's libraries"));
        }
        Ok(CreateOutcome::Created(account))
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
        self.fetch(remote_id).await
    }

    /// Create: serialized per instance; a name check ignoring case first,
    /// then created inactive with the member's password and exactly the
    /// libraries, read back, twins resolved, activated last.
    async fn create_account(&self, new: &NewAccount<'_>) -> Result<CreateOutcome, AdapterError> {
        refuse_empty(new.password)?;
        let libraries = self.checked_libraries(new.libraries).await?;
        let _guard = self.client.serialize(CREATE_LOCK).await;
        if let Some(taken) = self.named(new.username).await?.first() {
            return Ok(CreateOutcome::NameTaken {
                remote_id: taken.id.clone().unwrap_or_default(),
            });
        }
        let body = json!({
            "username": new.username,
            "password": new.password.expose_secret(),
            "type": "user",
            "isActive": false,
            "permissions": {
                "accessAllLibraries": false,
                "librariesAccessible": libraries,
            },
        });
        let created: Created = match self
            .client
            .post_json_sensitive("api/users", &body, true)
            .await
        {
            Ok(created) => created,
            // Taken meanwhile (`Username already taken`, 400).
            Err(AdapterError::Rejected(detail)) => {
                return match self.named(new.username).await?.first() {
                    Some(taken) => Ok(CreateOutcome::NameTaken {
                        remote_id: taken.id.clone().unwrap_or_default(),
                    }),
                    None => Err(AdapterError::Rejected(detail)),
                };
            }
            // The answer was lost or unreadable: it may have landed.
            Err(err @ (AdapterError::Transient(_) | AdapterError::Unknown(_))) => {
                return self.recover_create(new.username, err).await;
            }
            Err(err) => return Err(err),
        };
        let remote_id = created
            .user
            .and_then(|u| u.id)
            .filter(|id| !id.trim().is_empty());
        let Some(remote_id) = remote_id else {
            let error = AdapterError::Unknown("the create answer names no account".to_owned());
            return self.recover_create(new.username, error).await;
        };
        match self.finish_create(new, &remote_id, &libraries).await {
            Ok(outcome) => Ok(outcome),
            // Left inactive: Starr owns it and activates it with the next
            // run.
            Err(error) => Ok(CreateOutcome::Unfinished { remote_id, error }),
        }
    }

    /// `PATCH {isActive}`. Inactive refuses every token at once (no session
    /// is deleted: reactivation lets earlier devices back in). Already in
    /// effect: nothing is written.
    async fn set_enabled(
        &self,
        remote_id: &str,
        enabled: bool,
    ) -> Result<RemoteAccount, AdapterError> {
        let current = self.fetch_writable(remote_id).await?;
        if current.enabled == enabled {
            return Ok(current);
        }
        let after = self
            .patch(remote_id, &json!({ "isActive": enabled }), false)
            .await?;
        if after.enabled != enabled {
            return Err(read_back_differs("the enabled flag"));
        }
        Ok(after)
    }

    /// `PATCH {permissions: {accessAllLibraries: false, librariesAccessible}}`
    /// with exactly these IDs (never empty, only listed ones). Already
    /// granted: nothing is written.
    async fn set_libraries(
        &self,
        remote_id: &str,
        libraries: &NonEmpty<String>,
    ) -> Result<RemoteAccount, AdapterError> {
        let wanted = self.checked_libraries(libraries).await?;
        let current = self.fetch_writable(remote_id).await?;
        if grants(&current, &wanted) {
            return Ok(current);
        }
        let body = json!({
            "permissions": {
                "accessAllLibraries": false,
                "librariesAccessible": wanted,
            },
        });
        let after = self.patch(remote_id, &body, false).await?;
        if !grants(&after, &wanted) {
            return Err(read_back_differs("the library list"));
        }
        Ok(after)
    }

    /// `PATCH {password}` (never empty). Ends refresh sessions only:
    /// devices already signed in stay signed in.
    async fn set_password(
        &self,
        remote_id: &str,
        password: &SecretString,
    ) -> Result<(), AdapterError> {
        refuse_empty(password)?;
        self.fetch_writable(remote_id).await?;
        self.patch(
            remote_id,
            &json!({ "password": password.expose_secret() }),
            true,
        )
        .await?;
        Ok(())
    }

    /// Delete the account `plan` names: refused for another account and
    /// for a privileged one (read first); already gone is done without a
    /// write; read back as not found.
    async fn delete_account(&self, remote_id: &str, plan: &DeletePlan) -> Result<(), AdapterError> {
        plan.check(remote_id)?;
        match self.fetch_writable(remote_id).await {
            Ok(_) => {}
            Err(AdapterError::NotFound(_)) => return Ok(()),
            Err(err) => return Err(err),
        }
        match self.client.delete(&user_path(remote_id)).await {
            Ok(()) | Err(AdapterError::NotFound(_)) => {}
            Err(err) => return Err(err),
        }
        match self.fetch(remote_id).await {
            Err(AdapterError::NotFound(_)) => Ok(()),
            Ok(_) => Err(read_back_differs("the account")),
            Err(err) => Err(err),
        }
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
                &user(serde_json::json!({"id": "u1", "username": "x", "type": kind.clone()})),
                None,
            )
            .unwrap();
            assert_eq!(account.privileged, privileged, "{kind}");
        }
    }

    #[test]
    fn the_key_user_is_privileged_whatever_its_type() {
        let raw = serde_json::json!({"id": "me", "username": "starr", "type": "user"});
        assert!(remote(&user(raw.clone()), Some("me")).unwrap().privileged);
        assert!(!remote(&user(raw), Some("other")).unwrap().privileged);
    }

    #[test]
    fn accounts_without_id_or_name_are_not_read() {
        for raw in [
            serde_json::json!({"username": "x", "type": "user"}),
            serde_json::json!({"id": "", "username": "x", "type": "user"}),
            serde_json::json!({"id": "u1", "type": "user"}),
            serde_json::json!({"id": "u1", "username": "  ", "type": "user"}),
        ] {
            assert_eq!(remote(&user(raw.clone()), None), None, "{raw}");
        }
    }

    #[test]
    fn an_odd_creation_time_reads_as_unknown() {
        let dated = user(serde_json::json!({"id": "a", "createdAt": 1_796_679_816_223_i64}));
        let odd = user(serde_json::json!({"id": "b", "createdAt": "yesterday"}));
        assert_eq!(dated.created(), Some(1_796_679_816_223));
        assert_eq!(odd.created(), None);
        assert_eq!(by_age(&dated, &odd), Ordering::Less);
    }
}
