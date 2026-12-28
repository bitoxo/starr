//! Service instances. The credential is stored sealed; this module only
//! moves bytes and never sees plaintext. The listing type
//! [`ServiceInstance`] carries no credential at all; only
//! [`Database::service_connection`] (used by the worker) returns it.
//!
//! A changed URL or credential from the admin API waits as a candidate
//! ([`Candidate`]) next to the current values; only
//! [`Database::service_candidate`] reads it, for the check that decides
//! whether it is applied. Everything else opens the current values.

use chrono::{DateTime, TimeDelta, Utc};
use starr_core::adapters::SecretClass;

use crate::library_scans::{forget_scans, retry_scans};
use crate::outages::{OUTAGE_LASTS, only_busy};
use crate::{Database, DbError, ts};

/// A service instance as shown to admins.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServiceInstance {
    pub id: i64,
    pub adapter_type: String,
    pub name: String,
    pub base_url: String,
    /// Address members reach the web client at, for links; `None`: `base_url`.
    pub public_url: Option<String>,
    pub detected_version: Option<String>,
    pub capabilities: Vec<String>,
    /// The last check that counted (see `failing_since`).
    pub last_check_at: Option<DateTime<Utc>>,
    /// Error taxonomy code of that check; `None` if it succeeded or none
    /// ran yet.
    pub last_error: Option<String>,
    /// Since when its checks fail without a success in between. Set with
    /// `last_error` still `None`: one check could not reach it, which does
    /// not count before the next one fails too.
    pub failing_since: Option<DateTime<Utc>>,
    /// Sources: since when an admin paused writes to it; `None`
    /// while writes go out.
    pub writes_paused_at: Option<DateTime<Utc>>,
    /// Username of the admin who paused them.
    pub writes_paused_by: Option<String>,
    /// A changed URL or credential waiting for its check.
    pub candidate: Option<CandidateState>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

impl ServiceInstance {
    /// Whether the service was fine with Starr when it last gave a clear
    /// answer: an outage since then changes nothing, a refusal does until a
    /// check passes again.
    #[must_use]
    pub fn accepted(&self) -> bool {
        !self.capabilities.is_empty()
    }

    /// Whether the last check found the service older than the adapter's
    /// minimum version: Starr then writes nothing there.
    #[must_use]
    pub fn too_old(&self) -> bool {
        self.last_error.as_deref() == Some("version_unsupported")
    }
}

/// What admins see of a candidate: never its credential.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CandidateState {
    /// The new URL; `None` if the candidate keeps the current one.
    pub base_url: Option<String>,
    /// Whether it carries a new credential.
    pub credential: bool,
    /// Error code of the failed check against it; `None` while it waits.
    pub error: Option<String>,
    /// Since when it waits.
    pub since: DateTime<Utc>,
}

/// A sealed credential as stored: ciphertext, the recipient it was sealed
/// for, and the class of key that recipient belongs to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredCredential {
    pub ciphertext: Vec<u8>,
    pub recipient: String,
    pub class: SecretClass,
}

fn parse_class(raw: &str) -> Result<SecretClass, DbError> {
    SecretClass::parse(raw).ok_or_else(|| crate::unknown("credential class", raw))
}

/// What the worker needs to talk to an instance.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServiceConnection {
    pub id: i64,
    pub adapter_type: String,
    pub name: String,
    pub base_url: String,
    pub credential: StoredCredential,
    /// An admin paused writes to it: nothing may be added, monitored or
    /// searched there.
    pub writes_paused: bool,
}

#[derive(Debug)]
pub struct NewServiceInstance<'a> {
    pub adapter_type: &'a str,
    pub name: &'a str,
    pub base_url: &'a str,
    pub public_url: Option<&'a str>,
    pub credential: &'a StoredCredential,
}

/// Fields to change; `None` keeps the current value. `base_url` and
/// `credential` apply at once (as an applied candidate does); the admin
/// API stages them as `candidate` instead.
#[derive(Debug, Default)]
pub struct ServiceUpdate<'a> {
    pub name: Option<&'a str>,
    pub base_url: Option<&'a str>,
    /// `Some(None)` clears the public URL.
    #[allow(clippy::option_option)]
    pub public_url: Option<Option<&'a str>>,
    pub credential: Option<&'a StoredCredential>,
    /// Replaces any waiting candidate (and its error).
    pub candidate: Option<Candidate<'a>>,
}

/// A new URL and/or credential to check before it is applied; `None`
/// keeps the current value.
#[derive(Debug, Default, Clone, Copy)]
pub struct Candidate<'a> {
    pub base_url: Option<&'a str>,
    pub credential: Option<&'a StoredCredential>,
}

/// A candidate as the check sees it: the connection to probe (its values,
/// the current ones where it changes nothing) and what identifies it, so a
/// result is only stored for the candidate that was checked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CandidateConnection {
    pub connection: ServiceConnection,
    pending_base_url: Option<String>,
    pending_credential: Option<Vec<u8>>,
}

impl CandidateConnection {
    /// Whether the candidate carries a new URL.
    #[must_use]
    pub fn changes_base_url(&self) -> bool {
        self.pending_base_url.is_some()
    }
}

/// Outcome of one check, written by the worker.
#[derive(Debug)]
pub enum CheckOutcome<'a> {
    Ok {
        version: &'a str,
        capabilities: &'a [&'a str],
    },
    /// A clear no: a refused key, an unsupported version, trouble on
    /// Starr's side. Counts at once, and what the service offered no longer
    /// holds.
    Refused {
        /// Error taxonomy code.
        code: &'a str,
        /// Version, if the service reported one (e.g. below the minimum).
        version: Option<&'a str>,
    },
    /// Not reached, or no answer that says anything. What the service
    /// offered stays known.
    NoAnswer {
        /// Error taxonomy code.
        code: &'a str,
        /// Counts even if the check before was fine: somebody asked for it,
        /// or it is the second look. Otherwise the first in a row only
        /// starts `failing_since`.
        at_once: bool,
    },
}

impl CheckOutcome<'_> {
    /// A failure that is more than being busy.
    fn is_outage(&self) -> bool {
        match self {
            Self::Ok { .. } => false,
            Self::Refused { code, .. } | Self::NoAnswer { code, .. } => *code != "throttled",
        }
    }
}

/// What storing a check did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CheckStored {
    /// Something about the service is different from before.
    pub changed: bool,
    /// A new failure: when to look again, ahead of the next check of all.
    pub look_again: Option<TimeDelta>,
}

/// After how long a new failure is looked at again: longer than most
/// restarts take.
const LOOK_AGAIN: TimeDelta = TimeDelta::minutes(1);

/// How long after its first failure a service that cannot be reached is
/// looked at every minute, so that one that only took its time to start is
/// not shown as broken until the next check of all.
/// A first failure waits as long for the second one: later (Starr did not
/// run in between), the next failure is a first one again.
pub(crate) const NEWLY_FAILING: TimeDelta = TimeDelta::minutes(10);

/// After this long without a check nothing recent is left to protect: the
/// first failure counts.
const LONG_UNCHECKED: TimeDelta = TimeDelta::hours(1);

#[derive(sqlx::FromRow)]
struct CheckedRow {
    detected_version: Option<String>,
    capabilities: Option<String>,
    last_check_at: Option<DateTime<Utc>>,
    last_error: Option<String>,
    failing_since: Option<DateTime<Utc>>,
}

#[derive(sqlx::FromRow)]
struct ConnectionRow {
    id: i64,
    adapter_type: String,
    name: String,
    base_url: String,
    credential_sealed: Vec<u8>,
    credential_recipient: String,
    credential_class: String,
    writes_paused: bool,
}

macro_rules! connection_columns {
    () => {
        "id, adapter_type, name, base_url, credential_sealed, credential_recipient, credential_class, \
         writes_paused_at IS NOT NULL AS writes_paused"
    };
}

impl TryFrom<ConnectionRow> for ServiceConnection {
    type Error = DbError;

    fn try_from(row: ConnectionRow) -> Result<Self, DbError> {
        Ok(Self {
            id: row.id,
            adapter_type: row.adapter_type,
            name: row.name,
            base_url: row.base_url,
            credential: StoredCredential {
                ciphertext: row.credential_sealed,
                recipient: row.credential_recipient,
                class: parse_class(&row.credential_class)?,
            },
            writes_paused: row.writes_paused,
        })
    }
}

#[derive(sqlx::FromRow)]
struct Row {
    id: i64,
    adapter_type: String,
    name: String,
    base_url: String,
    public_url: Option<String>,
    detected_version: Option<String>,
    capabilities: Option<String>,
    last_check_at: Option<DateTime<Utc>>,
    last_error: Option<String>,
    failing_since: Option<DateTime<Utc>>,
    writes_paused_at: Option<DateTime<Utc>>,
    writes_paused_by: Option<String>,
    pending_at: Option<DateTime<Utc>>,
    pending_base_url: Option<String>,
    pending_credential: bool,
    pending_error: Option<String>,
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
}

/// The columns read into [`Row`], as a literal for `concat!`.
macro_rules! columns {
    () => {
        "id, adapter_type, name, base_url, public_url, detected_version, capabilities, \
         last_check_at, last_error, failing_since, writes_paused_at, writes_paused_by, pending_at, \
         pending_base_url, pending_credential_sealed IS NOT NULL AS pending_credential, \
         pending_error, created_at, updated_at"
    };
}

impl TryFrom<Row> for ServiceInstance {
    type Error = DbError;

    fn try_from(row: Row) -> Result<Self, DbError> {
        let capabilities = row
            .capabilities
            .as_deref()
            .map(serde_json::from_str)
            .transpose()?
            .unwrap_or_default();
        Ok(Self {
            id: row.id,
            adapter_type: row.adapter_type,
            name: row.name,
            base_url: row.base_url,
            public_url: row.public_url,
            detected_version: row.detected_version,
            capabilities,
            last_check_at: row.last_check_at,
            last_error: row.last_error,
            failing_since: row.failing_since,
            writes_paused_at: row.writes_paused_at,
            writes_paused_by: row.writes_paused_by,
            candidate: row.pending_at.map(|since| CandidateState {
                base_url: row.pending_base_url,
                credential: row.pending_credential,
                error: row.pending_error,
                since,
            }),
            created_at: row.created_at,
            updated_at: row.updated_at,
        })
    }
}

/// Assignments that clear the candidate, as a literal for `concat!`.
macro_rules! clear_candidate {
    () => {
        "pending_at = NULL, pending_base_url = NULL, pending_credential_sealed = NULL, \
         pending_credential_recipient = NULL, pending_credential_class = NULL, \
         pending_error = NULL"
    };
}

#[derive(sqlx::FromRow)]
struct CandidateRow {
    #[sqlx(flatten)]
    connection: ConnectionRow,
    pending_base_url: Option<String>,
    pending_credential_sealed: Option<Vec<u8>>,
}

impl TryFrom<CandidateRow> for CandidateConnection {
    type Error = DbError;

    fn try_from(row: CandidateRow) -> Result<Self, DbError> {
        Ok(Self {
            connection: row.connection.try_into()?,
            pending_base_url: row.pending_base_url,
            pending_credential: row.pending_credential_sealed,
        })
    }
}

/// A new address may be another server: the lists read from the old one go.
async fn drop_source_lists(tx: &mut sqlx::SqliteConnection, id: i64) -> Result<(), DbError> {
    sqlx::query("DELETE FROM source_lists WHERE service_instance_id = ?")
        .bind(id)
        .execute(&mut *tx)
        .await?;
    sqlx::query("DELETE FROM source_watched_artists WHERE service_instance_id = ?")
        .bind(id)
        .execute(tx)
        .await?;
    Ok(())
}

pub(crate) fn name_conflict(err: sqlx::Error) -> DbError {
    if let sqlx::Error::Database(db) = &err
        && db.is_unique_violation()
    {
        return DbError::ServiceNameTaken;
    }
    DbError::Sqlx(err)
}

impl Database {
    pub async fn create_service(
        &self,
        new: &NewServiceInstance<'_>,
        now: DateTime<Utc>,
    ) -> Result<ServiceInstance, DbError> {
        let row: Row = sqlx::query_as(concat!("INSERT INTO service_instance
                 (adapter_type, name, base_url, public_url, credential_sealed, credential_recipient, credential_class, created_at, updated_at)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)
             RETURNING ", columns!(), ""))
        .bind(new.adapter_type)
        .bind(new.name)
        .bind(new.base_url)
        .bind(new.public_url)
        .bind(&new.credential.ciphertext)
        .bind(&new.credential.recipient)
        .bind(new.credential.class.as_str())
        .bind(ts(now))
        .bind(ts(now))
        .fetch_one(self.pool())
        .await
        .map_err(name_conflict)?;
        row.try_into()
    }

    /// All instances, by name. Never the wishlist ([`crate::wishlist`]): it
    /// is no service.
    pub async fn list_services(&self) -> Result<Vec<ServiceInstance>, DbError> {
        let rows: Vec<Row> = sqlx::query_as(concat!(
            "SELECT ",
            columns!(),
            " FROM service_instance WHERE adapter_type <> 'wishlist'
              ORDER BY name COLLATE NOCASE, id"
        ))
        .fetch_all(self.pool())
        .await?;
        crate::readable(rows.into_iter().map(TryInto::try_into))
    }

    /// The instance `id`; `None` for the wishlist too.
    pub async fn get_service(&self, id: i64) -> Result<Option<ServiceInstance>, DbError> {
        let row: Option<Row> = sqlx::query_as(concat!(
            "SELECT ",
            columns!(),
            " FROM service_instance WHERE id = ? AND adapter_type <> 'wishlist'"
        ))
        .bind(id)
        .fetch_optional(self.pool())
        .await?;
        row.map(TryInto::try_into).transpose()
    }

    /// Apply `update`. A changed URL or credential invalidates the facts of
    /// the last check (they described another connection). A changed URL
    /// drops the source lists read from the old address; the settings picked
    /// from them stay with the instance until the lists read from the new
    /// address show they are not offered there
    /// ([`Database::store_source_lists`]). A `candidate` replaces the waiting
    /// one and leaves the current connection and its facts alone. `None` if
    /// the instance does not exist.
    pub async fn update_service(
        &self,
        id: i64,
        update: &ServiceUpdate<'_>,
        now: DateTime<Utc>,
    ) -> Result<Option<ServiceInstance>, DbError> {
        let connection_changed = update.base_url.is_some() || update.credential.is_some();
        let candidate = update.candidate.as_ref();
        let pending_credential = candidate.and_then(|c| c.credential);
        let mut tx = self.begin_write().await?;
        let row: Option<Row> = sqlx::query_as(concat!(
            "UPDATE service_instance SET
                 name = coalesce(?1, name),
                 base_url = coalesce(?2, base_url),
                 credential_sealed = coalesce(?3, credential_sealed),
                 credential_recipient = coalesce(?4, credential_recipient),
                 credential_class = coalesce(?8, credential_class),
                 detected_version = iif(?5, NULL, detected_version),
                 capabilities = iif(?5, NULL, capabilities),
                 last_check_at = iif(?5, NULL, last_check_at),
                 last_error = iif(?5, NULL, last_error),
                 failing_since = iif(?5, NULL, failing_since),
                 public_url = iif(?9, ?10, public_url),
                 pending_at = iif(?11, ?6, pending_at),
                 pending_base_url = iif(?11, ?12, pending_base_url),
                 pending_credential_sealed = iif(?11, ?13, pending_credential_sealed),
                 pending_credential_recipient = iif(?11, ?14, pending_credential_recipient),
                 pending_credential_class = iif(?11, ?15, pending_credential_class),
                 pending_error = iif(?11, NULL, pending_error),
                 updated_at = ?6
             WHERE id = ?7
             RETURNING ",
            columns!(),
            ""
        ))
        .bind(update.name)
        .bind(update.base_url)
        .bind(update.credential.map(|c| c.ciphertext.as_slice()))
        .bind(update.credential.map(|c| c.recipient.as_str()))
        .bind(connection_changed)
        .bind(ts(now))
        .bind(id)
        .bind(update.credential.map(|c| c.class.as_str()))
        .bind(update.public_url.is_some())
        .bind(update.public_url.flatten())
        .bind(candidate.is_some())
        .bind(candidate.and_then(|c| c.base_url))
        .bind(pending_credential.map(|c| c.ciphertext.as_slice()))
        .bind(pending_credential.map(|c| c.recipient.as_str()))
        .bind(pending_credential.map(|c| c.class.as_str()))
        .fetch_optional(&mut *tx)
        .await
        .map_err(name_conflict)?;
        if row.is_some() && update.base_url.is_some() {
            drop_source_lists(&mut tx, id).await?;
            forget_scans(&mut tx, id).await?;
        } else if row.is_some() && update.credential.is_some() {
            retry_scans(&mut tx, id).await?;
        }
        tx.commit().await?;
        row.map(TryInto::try_into).transpose()
    }

    /// Drop the waiting candidate of instance `id`. `None` if the instance
    /// does not exist, else whether there was a candidate.
    pub async fn discard_service_candidate(
        &self,
        id: i64,
        now: DateTime<Utc>,
    ) -> Result<Option<bool>, DbError> {
        let mut tx = self.begin_write().await?;
        let row: Option<(bool,)> =
            sqlx::query_as("SELECT pending_at IS NOT NULL FROM service_instance WHERE id = ?")
                .bind(id)
                .fetch_optional(&mut *tx)
                .await?;
        let Some((had,)) = row else {
            return Ok(None);
        };
        if had {
            sqlx::query(concat!(
                "UPDATE service_instance SET ",
                clear_candidate!(),
                ", updated_at = ? WHERE id = ?"
            ))
            .bind(ts(now))
            .bind(id)
            .execute(&mut *tx)
            .await?;
        }
        tx.commit().await?;
        Ok(Some(had))
    }

    /// The waiting candidate of instance `id`, as the connection to check;
    /// `None` if there is none (or no instance).
    pub async fn service_candidate(&self, id: i64) -> Result<Option<CandidateConnection>, DbError> {
        let row: Option<CandidateRow> = sqlx::query_as(
            "SELECT id, adapter_type, name,
                 coalesce(pending_base_url, base_url) AS base_url,
                 coalesce(pending_credential_sealed, credential_sealed) AS credential_sealed,
                 coalesce(pending_credential_recipient, credential_recipient) AS credential_recipient,
                 coalesce(pending_credential_class, credential_class) AS credential_class,
                 writes_paused_at IS NOT NULL AS writes_paused,
                 pending_base_url, pending_credential_sealed
             FROM service_instance WHERE id = ? AND pending_at IS NOT NULL",
        )
        .bind(id)
        .fetch_optional(self.pool())
        .await?;
        row.map(TryInto::try_into).transpose()
    }

    /// Apply the checked candidate: in one transaction it becomes the
    /// current URL and credential, the successful check its facts, and the
    /// candidate is cleared (a new URL drops the lists read from the old
    /// address, as [`Database::update_service`] does). Only if the waiting
    /// candidate is still the one checked; `false` otherwise.
    pub async fn apply_service_candidate(
        &self,
        checked: &CandidateConnection,
        version: &str,
        capabilities: &[&str],
        now: DateTime<Utc>,
    ) -> Result<bool, DbError> {
        let mut tx = self.begin_write().await?;
        let res = sqlx::query(concat!(
            "UPDATE service_instance SET
                 base_url = coalesce(pending_base_url, base_url),
                 credential_sealed = coalesce(pending_credential_sealed, credential_sealed),
                 credential_recipient = coalesce(pending_credential_recipient, credential_recipient),
                 credential_class = coalesce(pending_credential_class, credential_class),
                 detected_version = ?1,
                 capabilities = ?2,
                 last_check_at = ?3,
                 last_error = NULL,
                 failing_since = NULL,
                 updated_at = ?3, ",
            clear_candidate!(),
            " WHERE id = ?4 AND pending_at IS NOT NULL
                 AND pending_base_url IS ?5 AND pending_credential_sealed IS ?6"
        ))
        .bind(version)
        .bind(serde_json::to_string(capabilities)?)
        .bind(ts(now))
        .bind(checked.connection.id)
        .bind(checked.pending_base_url.as_deref())
        .bind(checked.pending_credential.as_deref())
        .execute(&mut *tx)
        .await?;
        let applied = res.rows_affected() == 1;
        if applied && checked.changes_base_url() {
            drop_source_lists(&mut tx, checked.connection.id).await?;
            forget_scans(&mut tx, checked.connection.id).await?;
        } else if applied {
            retry_scans(&mut tx, checked.connection.id).await?;
        }
        tx.commit().await?;
        Ok(applied)
    }

    /// Store the error `code` of the failed check of `checked`; the current
    /// connection and its facts stay. Only if the waiting candidate is
    /// still the one checked; `false` otherwise.
    pub async fn record_candidate_failure(
        &self,
        checked: &CandidateConnection,
        code: &str,
    ) -> Result<bool, DbError> {
        let res = sqlx::query(
            "UPDATE service_instance SET pending_error = ?
             WHERE id = ? AND pending_at IS NOT NULL
                 AND pending_base_url IS ? AND pending_credential_sealed IS ?",
        )
        .bind(code)
        .bind(checked.connection.id)
        .bind(checked.pending_base_url.as_deref())
        .bind(checked.pending_credential.as_deref())
        .execute(self.pool())
        .await?;
        Ok(res.rows_affected() == 1)
    }

    /// Pause writes to the instance (`paused_by`: the admin's username) or
    /// resume them (`None`). Pausing a paused instance keeps who paused it
    /// and since when; a call that changes nothing leaves the row alone.
    /// Returns the instance and whether it changed (decided inside the
    /// write transaction, so concurrent admins see one change), or `None`
    /// if the instance does not exist.
    pub async fn set_writes_paused(
        &self,
        id: i64,
        paused_by: Option<&str>,
        now: DateTime<Utc>,
    ) -> Result<Option<(ServiceInstance, bool)>, DbError> {
        let mut tx = self.begin_write().await?;
        let row: Option<(bool,)> = sqlx::query_as(
            "SELECT writes_paused_at IS NOT NULL FROM service_instance WHERE id = ?",
        )
        .bind(id)
        .fetch_optional(&mut *tx)
        .await?;
        let Some((was_paused,)) = row else {
            return Ok(None);
        };
        let changed = was_paused != paused_by.is_some();
        if changed {
            sqlx::query(
                "UPDATE service_instance SET writes_paused_at = iif(?1 IS NULL, NULL, ?2),
                     writes_paused_by = ?1, updated_at = ?2
                 WHERE id = ?3",
            )
            .bind(paused_by)
            .bind(ts(now))
            .bind(id)
            .execute(&mut *tx)
            .await?;
        }
        let row: Row = sqlx::query_as(concat!(
            "SELECT ",
            columns!(),
            " FROM service_instance WHERE id = ?"
        ))
        .bind(id)
        .fetch_one(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(Some((row.try_into()?, changed)))
    }

    /// Remove the instance from Starr (the service itself is untouched).
    /// Its service roles go by cascade (the oldest remaining catalog becomes
    /// the default where needed). Entitlements scoped to it go in the same
    /// transaction:
    /// `entitlement.service_instance_id` has no foreign key (the table
    /// predates `service_instance`), so this is where the reference is kept
    /// consistent. Refused for the last music server while the wishlist is
    /// the source of music ([`DbError::WishlistNeedsServer`]).
    pub async fn delete_service(&self, id: i64, now: DateTime<Utc>) -> Result<bool, DbError> {
        let mut tx = self.begin_write().await?;
        crate::wishlist::keep_last_music_server(&mut tx, id).await?;
        let name: Option<(String,)> =
            sqlx::query_as("SELECT name FROM service_instance WHERE id = ?")
                .bind(id)
                .fetch_optional(&mut *tx)
                .await?;
        if let Some((name,)) = &name {
            // Acquisitions stay (without instance); open ones fail first.
            crate::requests::fail_acquisitions_at(&mut tx, id, name, now).await?;
        }
        sqlx::query("DELETE FROM entitlement WHERE service_instance_id = ?")
            .bind(id)
            .execute(&mut *tx)
            .await?;
        let music = crate::categories::music_priority(&mut tx).await?;
        let res = sqlx::query("DELETE FROM service_instance WHERE id = ?")
            .bind(id)
            .execute(&mut *tx)
            .await?;
        // Its roles went by cascade; a removed default catalog hands over.
        Self::repair_default_catalogs(&mut tx).await?;
        crate::categories::hand_on_music_priority(&mut tx, music, now).await?;
        tx.commit().await?;
        Ok(res.rows_affected() == 1)
    }

    /// Whether a service instance with this id exists. Code that stores a
    /// non-null `entitlement.service_instance_id` must check this first (no
    /// foreign key enforces it).
    pub async fn service_exists(&self, id: i64) -> Result<bool, DbError> {
        let row: Option<(i64,)> = sqlx::query_as("SELECT 1 FROM service_instance WHERE id = ?")
            .bind(id)
            .fetch_optional(self.pool())
            .await?;
        Ok(row.is_some())
    }

    /// Connection data including the sealed credential. Opening it needs
    /// the key of its class: the worker's for service credentials, the web
    /// key for catalog tokens.
    pub async fn service_connection(&self, id: i64) -> Result<Option<ServiceConnection>, DbError> {
        let row: Option<ConnectionRow> = sqlx::query_as(concat!(
            "SELECT ",
            connection_columns!(),
            " FROM service_instance WHERE id = ?"
        ))
        .bind(id)
        .fetch_optional(self.pool())
        .await?;
        row.map(TryInto::try_into).transpose()
    }

    /// Connections of every instance of `adapter_type` whose credential is
    /// of `class` (the worker re-seals TMDB instances still sealed with its
    /// own key).
    pub async fn service_connections_of(
        &self,
        adapter_type: &str,
        class: SecretClass,
    ) -> Result<Vec<ServiceConnection>, DbError> {
        let rows: Vec<ConnectionRow> = sqlx::query_as(concat!(
            "SELECT ",
            connection_columns!(),
            " FROM service_instance WHERE adapter_type = ? AND credential_class = ? ORDER BY id"
        ))
        .bind(adapter_type)
        .bind(class.as_str())
        .fetch_all(self.pool())
        .await?;
        crate::readable(rows.into_iter().map(TryInto::try_into))
    }

    /// Replace the credential of `conn` with `resealed` (same secret, other
    /// key or class), keeping the facts of the last check: the connection is
    /// the same. Only if the stored credential is still the one in `conn`;
    /// `false` if it changed meanwhile (the admin entered a new key).
    pub async fn reseal_credential(
        &self,
        conn: &ServiceConnection,
        resealed: &StoredCredential,
    ) -> Result<bool, DbError> {
        let res = sqlx::query(
            "UPDATE service_instance SET
                 credential_sealed = ?, credential_recipient = ?, credential_class = ?
             WHERE id = ? AND credential_sealed = ? AND credential_class = ?",
        )
        .bind(&resealed.ciphertext)
        .bind(&resealed.recipient)
        .bind(resealed.class.as_str())
        .bind(conn.id)
        .bind(&conn.credential.ciphertext)
        .bind(conn.credential.class.as_str())
        .execute(self.pool())
        .await?;
        Ok(res.rows_affected() == 1)
    }

    /// Mark one instance's credential as unreadable with error `code` (it
    /// could not be opened, e.g. while re-sealing).
    pub async fn mark_credential_unreadable(
        &self,
        id: i64,
        code: &str,
        now: DateTime<Utc>,
    ) -> Result<(), DbError> {
        sqlx::query(
            "UPDATE service_instance SET last_error = ?1, last_check_at = ?2, capabilities = NULL,
                 failing_since = coalesce(failing_since, ?2)
             WHERE id = ?3",
        )
        .bind(code)
        .bind(ts(now))
        .bind(id)
        .execute(self.pool())
        .await?;
        Ok(())
    }

    /// Ids of all instances to check (not the wishlist: nothing answers).
    pub async fn service_ids(&self) -> Result<Vec<i64>, DbError> {
        let rows: Vec<(i64,)> = sqlx::query_as(
            "SELECT id FROM service_instance WHERE adapter_type <> 'wishlist' ORDER BY id",
        )
        .fetch_all(self.pool())
        .await?;
        Ok(rows.into_iter().map(|(id,)| id).collect())
    }

    /// After the key of `class` was lost or replaced: mark every service
    /// whose credential of that class was sealed for another recipient than
    /// `current` with error `code`, so the UI asks for the API key again,
    /// and clear the mark from services `current` can open again. Returns
    /// how many are marked. Credentials of the other class are untouched:
    /// they belong to the other key.
    pub async fn mark_credentials_unreadable(
        &self,
        class: SecretClass,
        current: &str,
        code: &str,
        now: DateTime<Utc>,
    ) -> Result<u64, DbError> {
        let mut tx = self.begin_write().await?;
        // The right key is back (e.g. restored from backup): the flag no
        // longer applies; show these as "not checked yet".
        sqlx::query(
            "UPDATE service_instance SET last_error = NULL, last_check_at = NULL,
                 failing_since = NULL
             WHERE credential_recipient = ? AND last_error = ? AND credential_class = ?",
        )
        .bind(current)
        .bind(code)
        .bind(class.as_str())
        .execute(&mut *tx)
        .await?;
        let res = sqlx::query(
            "UPDATE service_instance SET last_error = ?1, last_check_at = ?2, capabilities = NULL,
                 failing_since = coalesce(failing_since, ?2)
             WHERE credential_recipient <> ?3 AND credential_class = ?4
               AND adapter_type <> 'wishlist'",
        )
        .bind(code)
        .bind(ts(now))
        .bind(current)
        .bind(class.as_str())
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(res.rows_affected())
    }

    /// Store the result of a check of `checked` (the connection the check
    /// used). Ignored (`None`) if the URL or credential changed meanwhile:
    /// the result describes a connection that no longer exists.
    pub async fn record_service_check(
        &self,
        checked: &ServiceConnection,
        outcome: &CheckOutcome<'_>,
        now: DateTime<Utc>,
    ) -> Result<Option<CheckStored>, DbError> {
        let mut tx = self.begin_write().await?;
        let before: Option<CheckedRow> = sqlx::query_as(
            "SELECT detected_version, capabilities, last_check_at, last_error, failing_since
             FROM service_instance WHERE id = ? AND base_url = ? AND credential_sealed = ?",
        )
        .bind(checked.id)
        .bind(&checked.base_url)
        .bind(&checked.credential.ciphertext)
        .fetch_optional(&mut *tx)
        .await?;
        let Some(before) = before else {
            return Ok(None);
        };
        // A first failure that nothing followed is over: too long ago, or
        // the service passed a check of a release that does not know the
        // column (after a rollback).
        let pending = before.failing_since.filter(|since| {
            before.last_error.is_some()
                || (now - *since <= NEWLY_FAILING
                    && before.last_check_at.is_none_or(|at| at <= *since))
        });
        let busy_until_now = outcome.is_outage() && only_busy(&mut tx, checked.id).await?;
        let since = pending.filter(|_| !busy_until_now).unwrap_or(now);
        let (after, look_again) = match outcome {
            CheckOutcome::Ok {
                version,
                capabilities,
            } => (
                CheckedRow {
                    detected_version: Some((*version).to_owned()),
                    capabilities: Some(serde_json::to_string(capabilities)?),
                    last_check_at: Some(now),
                    last_error: None,
                    failing_since: None,
                },
                None,
            ),
            CheckOutcome::Refused { code, version } => (
                CheckedRow {
                    detected_version: version
                        .map(str::to_owned)
                        .or_else(|| before.detected_version.clone()),
                    capabilities: None,
                    last_check_at: Some(now),
                    last_error: Some((*code).to_owned()),
                    failing_since: Some(since),
                },
                // Once more, in case something in between refused (a proxy),
                // and when the admins would be told; not more often, as
                // services lock logins that keep failing.
                if pending.is_none() {
                    Some(LOOK_AGAIN)
                } else {
                    Some(since + OUTAGE_LASTS - now).filter(|left| *left > TimeDelta::zero())
                },
            ),
            CheckOutcome::NoAnswer { code, at_once } => {
                let long_unchecked = before
                    .last_check_at
                    .is_some_and(|at| now - at > LONG_UNCHECKED);
                let counts = *at_once || pending.is_some() || long_unchecked;
                (
                    CheckedRow {
                        detected_version: before.detected_version.clone(),
                        capabilities: before.capabilities.clone(),
                        last_check_at: if counts {
                            Some(now)
                        } else {
                            before.last_check_at
                        },
                        last_error: if counts {
                            Some((*code).to_owned())
                        } else {
                            before.last_error.clone()
                        },
                        failing_since: Some(since),
                    },
                    // One that asks for fewer requests gets no extra ones.
                    (!counts || (*code != "throttled" && now - since < NEWLY_FAILING))
                        .then_some(LOOK_AGAIN),
                )
            }
        };
        sqlx::query(
            "UPDATE service_instance SET detected_version = ?, capabilities = ?,
                 last_check_at = ?, last_error = ?, failing_since = ?
             WHERE id = ?",
        )
        .bind(&after.detected_version)
        .bind(&after.capabilities)
        .bind(after.last_check_at.map(ts))
        .bind(&after.last_error)
        .bind(after.failing_since.map(ts))
        .bind(checked.id)
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(Some(CheckStored {
            changed: before.last_check_at.is_none()
                || before.last_error != after.last_error
                || before.failing_since.is_some() != after.failing_since.is_some()
                || before.detected_version != after.detected_version
                || before.capabilities != after.capabilities,
            look_again,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::t0;

    fn cred(bytes: &[u8]) -> StoredCredential {
        StoredCredential {
            ciphertext: bytes.to_vec(),
            recipient: "age1test".to_owned(),
            class: SecretClass::ServiceCredential,
        }
    }

    async fn radarr(db: &Database, name: &str) -> ServiceInstance {
        db.create_service(
            &NewServiceInstance {
                adapter_type: "radarr",
                name,
                base_url: "http://radarr:7878",
                public_url: None,
                credential: &cred(b"sealed"),
            },
            t0(),
        )
        .await
        .unwrap()
    }

    #[tokio::test]
    async fn create_list_get_delete() {
        let db = Database::open_in_memory().await.unwrap();
        let created = radarr(&db, "Movies").await;
        assert_eq!(created.detected_version, None);
        assert_eq!(created.capabilities, Vec::<String>::new());
        assert_eq!(db.list_services().await.unwrap(), vec![created.clone()]);
        assert_eq!(
            db.get_service(created.id).await.unwrap(),
            Some(created.clone())
        );
        let conn = db.service_connection(created.id).await.unwrap().unwrap();
        assert_eq!(conn.credential, cred(b"sealed"));
        assert!(db.delete_service(created.id, t0()).await.unwrap());
        assert!(!db.delete_service(created.id, t0()).await.unwrap());
        assert_eq!(db.get_service(created.id).await.unwrap(), None);
    }

    #[tokio::test]
    async fn names_are_unique_case_insensitively() {
        let db = Database::open_in_memory().await.unwrap();
        let first = radarr(&db, "Movies").await;
        let err = db
            .create_service(
                &NewServiceInstance {
                    adapter_type: "radarr",
                    name: "movies",
                    base_url: "http://other",
                    public_url: None,
                    credential: &cred(b"x"),
                },
                t0(),
            )
            .await
            .unwrap_err();
        assert!(matches!(err, DbError::ServiceNameTaken), "{err}");
        let other = radarr(&db, "4K").await;
        let err = db
            .update_service(
                other.id,
                &ServiceUpdate {
                    name: Some("MOVIES"),
                    ..ServiceUpdate::default()
                },
                t0(),
            )
            .await
            .unwrap_err();
        assert!(matches!(err, DbError::ServiceNameTaken), "{err}");
        assert_ne!(first.id, other.id);
    }

    #[tokio::test]
    async fn check_results_are_stored_and_connection_changes_reset_them() {
        let db = Database::open_in_memory().await.unwrap();
        let s = radarr(&db, "Movies").await;
        let conn = db.service_connection(s.id).await.unwrap().unwrap();
        let later = t0() + chrono::TimeDelta::minutes(1);
        let stored = db
            .record_service_check(
                &conn,
                &CheckOutcome::Ok {
                    version: "6.4.4.10685",
                    capabilities: &["requests"],
                },
                later,
            )
            .await
            .unwrap();
        assert!(stored.unwrap().changed);
        let s = db.get_service(s.id).await.unwrap().unwrap();
        assert_eq!(s.detected_version.as_deref(), Some("6.4.4.10685"));
        assert_eq!(s.capabilities, vec!["requests"]);
        assert_eq!(s.last_check_at, Some(later));
        assert_eq!(s.last_error, None);

        // A failure keeps the last known version unless a new one is reported.
        db.record_service_check(
            &conn,
            &CheckOutcome::Refused {
                code: "credentials_invalid",
                version: None,
            },
            later,
        )
        .await
        .unwrap();
        let s = db.get_service(s.id).await.unwrap().unwrap();
        assert_eq!(s.last_error.as_deref(), Some("credentials_invalid"));
        assert_eq!(s.detected_version.as_deref(), Some("6.4.4.10685"));
        assert_eq!(s.capabilities, Vec::<String>::new());

        // Rename keeps the facts; a new credential resets them.
        let renamed = db
            .update_service(
                s.id,
                &ServiceUpdate {
                    name: Some("Films"),
                    ..ServiceUpdate::default()
                },
                later,
            )
            .await
            .unwrap()
            .unwrap();
        assert_eq!(renamed.name, "Films");
        assert_eq!(renamed.last_error.as_deref(), Some("credentials_invalid"));
        let rekeyed = db
            .update_service(
                s.id,
                &ServiceUpdate {
                    credential: Some(&cred(b"new")),
                    ..ServiceUpdate::default()
                },
                later,
            )
            .await
            .unwrap()
            .unwrap();
        assert_eq!(rekeyed.last_error, None);
        assert_eq!(rekeyed.detected_version, None);
        assert_eq!(rekeyed.last_check_at, None);

        // A check that ran against the old credential is discarded.
        let stale = db
            .record_service_check(
                &conn,
                &CheckOutcome::Ok {
                    version: "6.4.4.10685",
                    capabilities: &[],
                },
                later,
            )
            .await
            .unwrap();
        assert_eq!(stale, None);
        assert_eq!(
            db.update_service(999, &ServiceUpdate::default(), later)
                .await
                .unwrap(),
            None
        );
    }

    #[tokio::test]
    async fn deleting_an_instance_removes_entitlements_scoped_to_it() {
        let db = Database::open_in_memory().await.unwrap();
        let movies = radarr(&db, "Movies").await;
        let other = radarr(&db, "4K").await;
        assert!(db.service_exists(movies.id).await.unwrap());
        sqlx::query(
            "INSERT INTO member (username, display_name, created_at) VALUES ('mia', 'Mia', ?)",
        )
        .bind(ts(t0()))
        .execute(db.pool())
        .await
        .unwrap();
        for instance in [None, Some(movies.id), Some(other.id)] {
            sqlx::query(
                "INSERT INTO entitlement (member_id, category, service_instance_id, enabled, updated_at)
                 VALUES (1, 'movies', ?, 1, ?)",
            )
            .bind(instance)
            .bind(ts(t0()))
            .execute(db.pool())
            .await
            .unwrap();
        }

        assert!(db.delete_service(movies.id, t0()).await.unwrap());

        let left: Vec<(Option<i64>,)> = sqlx::query_as(
            "SELECT service_instance_id FROM entitlement ORDER BY service_instance_id",
        )
        .fetch_all(db.pool())
        .await
        .unwrap();
        assert_eq!(left, vec![(None,), (Some(other.id),)]);
        assert!(!db.service_exists(movies.id).await.unwrap());
    }

    #[tokio::test]
    async fn unreadable_marks_and_reseals_stay_within_their_class() {
        let db = Database::open_in_memory().await.unwrap();
        let radarr = radarr(&db, "Movies").await;
        let tmdb = db
            .create_service(
                &NewServiceInstance {
                    adapter_type: "tmdb",
                    name: "TMDB",
                    base_url: "https://api.themoviedb.org",
                    public_url: None,
                    credential: &cred(b"tmdb-sealed"),
                },
                t0(),
            )
            .await
            .unwrap();
        // Re-seal TMDB to the web key: class and recipient change together.
        let conn = db.service_connection(tmdb.id).await.unwrap().unwrap();
        let web = StoredCredential {
            ciphertext: b"tmdb-web".to_vec(),
            recipient: "age1web".to_owned(),
            class: SecretClass::CatalogReadToken,
        };
        assert!(db.reseal_credential(&conn, &web).await.unwrap());
        // The stale connection no longer matches: nothing is overwritten.
        assert!(!db.reseal_credential(&conn, &web).await.unwrap());
        assert_eq!(
            db.service_connection(tmdb.id)
                .await
                .unwrap()
                .unwrap()
                .credential,
            web
        );
        assert_eq!(
            db.service_connections_of("tmdb", SecretClass::ServiceCredential)
                .await
                .unwrap(),
            vec![]
        );

        // A new worker key marks service credentials only, a new web key
        // catalog tokens only.
        let marked = db
            .mark_credentials_unreadable(SecretClass::ServiceCredential, "age1new", "x", t0())
            .await
            .unwrap();
        assert_eq!(marked, 1);
        let get = |id| {
            let db = db.clone();
            async move { db.get_service(id).await.unwrap().unwrap().last_error }
        };
        assert_eq!(get(radarr.id).await.as_deref(), Some("x"));
        assert_eq!(get(tmdb.id).await, None);
        let marked = db
            .mark_credentials_unreadable(SecretClass::CatalogReadToken, "age1web", "x", t0())
            .await
            .unwrap();
        assert_eq!(marked, 0);
        db.mark_credentials_unreadable(SecretClass::CatalogReadToken, "age1other", "x", t0())
            .await
            .unwrap();
        assert_eq!(get(tmdb.id).await.as_deref(), Some("x"));
    }

    #[tokio::test]
    async fn public_urls_are_set_kept_and_cleared_without_resetting_checks() {
        let db = Database::open_in_memory().await.unwrap();
        let s = radarr(&db, "Watch").await;
        assert_eq!(s.public_url, None);
        let conn = db.service_connection(s.id).await.unwrap().unwrap();
        db.record_service_check(
            &conn,
            &CheckOutcome::Ok {
                version: "12.3.0",
                capabilities: &["libraries"],
            },
            t0(),
        )
        .await
        .unwrap();
        let set = |url| ServiceUpdate {
            public_url: Some(url),
            ..ServiceUpdate::default()
        };
        let s = db
            .update_service(s.id, &set(Some("https://watch.example.com")), t0())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(s.public_url.as_deref(), Some("https://watch.example.com"));
        assert_eq!(s.detected_version.as_deref(), Some("12.3.0"), "check kept");
        let s = db
            .update_service(
                s.id,
                &ServiceUpdate {
                    name: Some("Jellyfin"),
                    ..ServiceUpdate::default()
                },
                t0(),
            )
            .await
            .unwrap()
            .unwrap();
        assert_eq!(s.public_url.as_deref(), Some("https://watch.example.com"));
        let s = db
            .update_service(s.id, &set(None), t0())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(s.public_url, None);
    }

    #[tokio::test]
    async fn writes_are_paused_by_an_admin_and_resumed() {
        let db = Database::open_in_memory().await.unwrap();
        let s = radarr(&db, "Movies").await;
        assert_eq!((s.writes_paused_at, s.writes_paused_by), (None, None));
        let conn = db.service_connection(s.id).await.unwrap().unwrap();
        assert!(!conn.writes_paused);

        let (paused, changed) = db
            .set_writes_paused(s.id, Some("root"), t0())
            .await
            .unwrap()
            .unwrap();
        assert!(changed);
        assert_eq!(paused.writes_paused_at, Some(t0()));
        assert_eq!(paused.writes_paused_by.as_deref(), Some("root"));
        let conn = db.service_connection(s.id).await.unwrap().unwrap();
        assert!(conn.writes_paused);

        // Pausing again keeps who paused it and since when.
        let later = t0() + chrono::TimeDelta::minutes(5);
        let (again, changed) = db
            .set_writes_paused(s.id, Some("other"), later)
            .await
            .unwrap()
            .unwrap();
        assert!(!changed);
        assert_eq!(
            again.updated_at, paused.updated_at,
            "a no-op leaves the row"
        );
        assert_eq!(again.writes_paused_at, Some(t0()));
        assert_eq!(again.writes_paused_by.as_deref(), Some("root"));

        let (resumed, changed) = db
            .set_writes_paused(s.id, None, later)
            .await
            .unwrap()
            .unwrap();
        assert!(changed);
        assert_eq!(
            (resumed.writes_paused_at, resumed.writes_paused_by),
            (None, None)
        );
        let conn = db.service_connection(s.id).await.unwrap().unwrap();
        assert!(!conn.writes_paused);
        assert_eq!(db.set_writes_paused(999, None, later).await.unwrap(), None);
    }

    fn candidate<'a>(
        base_url: Option<&'a str>,
        credential: Option<&'a StoredCredential>,
    ) -> ServiceUpdate<'a> {
        ServiceUpdate {
            candidate: Some(Candidate {
                base_url,
                credential,
            }),
            ..ServiceUpdate::default()
        }
    }

    async fn checked(db: &Database, s: &ServiceInstance) {
        let conn = db.service_connection(s.id).await.unwrap().unwrap();
        db.record_service_check(
            &conn,
            &CheckOutcome::Ok {
                version: "6.4.4.10685",
                capabilities: &["requests"],
            },
            t0(),
        )
        .await
        .unwrap();
    }

    #[tokio::test]
    async fn a_candidate_waits_beside_the_current_connection() {
        let db = Database::open_in_memory().await.unwrap();
        let s = radarr(&db, "Movies").await;
        checked(&db, &s).await;
        assert_eq!(db.service_candidate(s.id).await.unwrap(), None);
        let later = t0() + chrono::TimeDelta::minutes(1);

        // Name applies at once; URL and key wait, the facts stay.
        let staged = db
            .update_service(
                s.id,
                &ServiceUpdate {
                    name: Some("Films"),
                    ..candidate(Some("http://radarr.lan:7878"), Some(&cred(b"new")))
                },
                later,
            )
            .await
            .unwrap()
            .unwrap();
        assert_eq!(staged.name, "Films");
        assert_eq!(staged.base_url, "http://radarr:7878");
        assert_eq!(staged.detected_version.as_deref(), Some("6.4.4.10685"));
        assert_eq!(staged.capabilities, vec!["requests"]);
        assert_eq!(
            staged.candidate,
            Some(CandidateState {
                base_url: Some("http://radarr.lan:7878".to_owned()),
                credential: true,
                error: None,
                since: later,
            })
        );
        // Everything else keeps opening the current connection.
        let current = db.service_connection(s.id).await.unwrap().unwrap();
        assert_eq!(current.base_url, "http://radarr:7878");
        assert_eq!(current.credential, cred(b"sealed"));
        // The check sees the candidate.
        let cand = db.service_candidate(s.id).await.unwrap().unwrap();
        assert_eq!(cand.connection.base_url, "http://radarr.lan:7878");
        assert_eq!(cand.connection.credential, cred(b"new"));
        assert_eq!(cand.connection.name, "Films");

        // A failed check keeps the current values and marks the candidate.
        assert!(
            db.record_candidate_failure(&cand, "transient")
                .await
                .unwrap()
        );
        let s2 = db.get_service(s.id).await.unwrap().unwrap();
        assert_eq!(s2.base_url, "http://radarr:7878");
        assert_eq!(s2.last_error, None);
        assert_eq!(
            s2.candidate.as_ref().and_then(|c| c.error.as_deref()),
            Some("transient")
        );

        // A new candidate replaces it (and its error): only the key here,
        // the current URL serves.
        let replaced = db
            .update_service(s.id, &candidate(None, Some(&cred(b"newer"))), later)
            .await
            .unwrap()
            .unwrap();
        let state = replaced.candidate.unwrap();
        assert_eq!(
            (state.base_url, state.credential, state.error),
            (None, true, None)
        );
        let cand2 = db.service_candidate(s.id).await.unwrap().unwrap();
        assert_eq!(cand2.connection.base_url, "http://radarr:7878");
        assert_eq!(cand2.connection.credential, cred(b"newer"));
        // Results for the replaced candidate are dropped.
        assert!(
            !db.record_candidate_failure(&cand, "transient")
                .await
                .unwrap()
        );
        assert!(
            !db.apply_service_candidate(&cand, "1", &[], later)
                .await
                .unwrap()
        );
        assert_eq!(
            db.get_service(s.id)
                .await
                .unwrap()
                .unwrap()
                .candidate
                .unwrap()
                .error,
            None
        );

        // A rename leaves the candidate alone.
        let renamed = db
            .update_service(
                s.id,
                &ServiceUpdate {
                    name: Some("Movies"),
                    ..ServiceUpdate::default()
                },
                later,
            )
            .await
            .unwrap()
            .unwrap();
        assert!(renamed.candidate.is_some());
    }

    #[tokio::test]
    async fn a_checked_candidate_is_applied_in_one_go() {
        let db = Database::open_in_memory().await.unwrap();
        let s = radarr(&db, "Movies").await;
        checked(&db, &s).await;
        db.store_source_lists(s.id, &[], &[], &[], t0())
            .await
            .unwrap();
        db.update_service(
            s.id,
            &candidate(Some("http://radarr.lan:7878"), Some(&cred(b"new"))),
            t0(),
        )
        .await
        .unwrap();
        let cand = db.service_candidate(s.id).await.unwrap().unwrap();
        assert!(cand.changes_base_url());
        let later = t0() + chrono::TimeDelta::minutes(1);

        assert!(
            db.apply_service_candidate(&cand, "6.5.0", &["requests"], later)
                .await
                .unwrap()
        );
        let s = db.get_service(s.id).await.unwrap().unwrap();
        assert_eq!(s.base_url, "http://radarr.lan:7878");
        assert_eq!(s.detected_version.as_deref(), Some("6.5.0"));
        assert_eq!(s.last_check_at, Some(later));
        assert_eq!(s.last_error, None);
        assert_eq!(s.candidate, None);
        let conn = db.service_connection(s.id).await.unwrap().unwrap();
        assert_eq!(conn.credential, cred(b"new"));
        assert_eq!(db.service_candidate(s.id).await.unwrap(), None);
        // The lists of the old address are gone.
        assert_eq!(db.source_lists(s.id).await.unwrap(), None);
        // Applying twice changes nothing.
        assert!(
            !db.apply_service_candidate(&cand, "6.5.0", &[], later)
                .await
                .unwrap()
        );

        // A key-only candidate keeps the URL and the lists.
        db.store_source_lists(s.id, &[], &[], &[], t0())
            .await
            .unwrap();
        db.update_service(s.id, &candidate(None, Some(&cred(b"newest"))), t0())
            .await
            .unwrap();
        let cand = db.service_candidate(s.id).await.unwrap().unwrap();
        assert!(!cand.changes_base_url());
        assert!(
            db.apply_service_candidate(&cand, "6.5.0", &[], later)
                .await
                .unwrap()
        );
        let conn = db.service_connection(s.id).await.unwrap().unwrap();
        assert_eq!(conn.base_url, "http://radarr.lan:7878");
        assert_eq!(conn.credential, cred(b"newest"));
        assert!(db.source_lists(s.id).await.unwrap().is_some());
    }

    #[tokio::test]
    async fn a_candidate_is_discarded_and_goes_with_its_instance() {
        let db = Database::open_in_memory().await.unwrap();
        let s = radarr(&db, "Movies").await;
        assert_eq!(
            db.discard_service_candidate(s.id, t0()).await.unwrap(),
            Some(false)
        );
        db.update_service(s.id, &candidate(Some("http://typo"), None), t0())
            .await
            .unwrap();
        assert_eq!(
            db.discard_service_candidate(s.id, t0()).await.unwrap(),
            Some(true)
        );
        let s2 = db.get_service(s.id).await.unwrap().unwrap();
        assert_eq!(s2.candidate, None);
        assert_eq!(s2.base_url, "http://radarr:7878");
        assert_eq!(db.service_candidate(s.id).await.unwrap(), None);
        assert_eq!(db.discard_service_candidate(999, t0()).await.unwrap(), None);

        db.update_service(s.id, &candidate(Some("http://typo"), None), t0())
            .await
            .unwrap();
        assert!(db.delete_service(s.id, t0()).await.unwrap());
        assert_eq!(db.service_candidate(s.id).await.unwrap(), None);
    }

    #[tokio::test]
    async fn service_ids_are_listed() {
        let db = Database::open_in_memory().await.unwrap();
        radarr(&db, "A").await;
        radarr(&db, "B").await;
        assert_eq!(db.service_ids().await.unwrap().len(), 2);
    }

    /// A first failure waits ten minutes for the second one, and one left
    /// over from before a success (a release that does not know the column)
    /// is none. A new outage is looked at every minute for ten minutes.
    #[tokio::test]
    async fn only_a_recent_first_failure_makes_the_next_one_count() {
        let db = Database::open_in_memory().await.unwrap();
        let id = radarr(&db, "Movies").await.id;
        let conn = db.service_connection(id).await.unwrap().unwrap();
        let fail = async |code, minutes| {
            let outcome = CheckOutcome::NoAnswer {
                code,
                at_once: false,
            };
            let now = t0() + TimeDelta::minutes(minutes);
            let stored = db.record_service_check(&conn, &outcome, now).await;
            let service = db.get_service(id).await.unwrap().unwrap();
            (
                stored.unwrap().unwrap().look_again.is_some(),
                service.last_error,
                service.failing_since.map(|at| (at - t0()).num_minutes()),
            )
        };
        let transient = || Some("transient".to_owned());
        assert_eq!(fail("transient", 0).await, (true, None, Some(0)));
        // Starr did not run for a while.
        assert_eq!(fail("transient", 90).await, (true, None, Some(90)));
        // 0.16 found it working.
        sqlx::query("UPDATE service_instance SET last_check_at = ?")
            .bind(ts(t0() + TimeDelta::minutes(100)))
            .execute(db.pool())
            .await
            .unwrap();
        assert_eq!(fail("transient", 101).await, (true, None, Some(101)));
        assert_eq!(fail("transient", 102).await, (true, transient(), Some(101)));
        assert!(!fail("throttled", 103).await.0);
        assert_eq!(
            fail("transient", 111).await,
            (true, transient(), Some(111)),
            "it answered at 103, if only to say that it is busy"
        );
    }

    /// A refusal is looked at after a minute and once more when the admins
    /// would be told, never again and again. After a long time without checks
    /// the first failure counts.
    #[tokio::test]
    async fn a_refusal_is_repeated_twice_and_old_knowledge_not_protected() {
        let db = Database::open_in_memory().await.unwrap();
        let id = radarr(&db, "Movies").await.id;
        let conn = db.service_connection(id).await.unwrap().unwrap();
        let record = async |outcome: CheckOutcome<'_>, minutes| {
            let now = t0() + TimeDelta::minutes(minutes);
            db.record_service_check(&conn, &outcome, now)
                .await
                .unwrap()
                .unwrap()
                .look_again
                .map(|after| after.num_minutes())
        };
        let refused = || CheckOutcome::Refused {
            code: "credentials_invalid",
            version: None,
        };
        assert_eq!(record(refused(), 0).await, Some(1));
        assert_eq!(record(refused(), 1).await, Some(4));
        assert_eq!(record(refused(), 5).await, None);

        let fine = CheckOutcome::Ok {
            version: "6.0.0.0",
            capabilities: &[],
        };
        assert_eq!(record(fine, 6).await, None);
        let away = CheckOutcome::NoAnswer {
            code: "transient",
            at_once: false,
        };
        assert_eq!(record(away, 67).await, Some(1));
        let service = db.get_service(id).await.unwrap().unwrap();
        assert_eq!(service.last_error.as_deref(), Some("transient"));
    }
}
