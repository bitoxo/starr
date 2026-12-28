//! `services.check`: open the credential, run the adapter's probe, store
//! version, capabilities and error code, report per instance.
//!
//! Scheduled for all instances, side by side. An instance that was fine and
//! now cannot be reached is looked at again a minute later, alone, and only
//! that second failure counts; a refusal counts at once, and so does every
//! result of a check of one instance (`instanceId`).
//!
//! With `"candidate": true` (and `instanceId`) it checks the instance's
//! waiting candidate instead: a changed URL or credential is applied only
//! once a check against it succeeded. The payload names no secret; the
//! candidate is read from the database.

use std::collections::BTreeMap;
use std::time::Duration;

use secrecy::SecretString;
use starr_adapter_kit::{ClientPool, Endpoint, ServiceClient};
use starr_core::adapters::{AdapterDescriptor, AdapterError, Capability, SecretClass};
use starr_core::categories::RoleKind;
use starr_core::jobs::{Expectation, ItemOutcome, JobKind, Report, ReportItem, Trigger};
use starr_db::audit::{ActorKind, AuditEntry};
use starr_db::jobs::NewJob;
use starr_db::services::{CandidateConnection, CheckOutcome, CheckStored, ServiceConnection};
use starr_db::{Database, DbError};
use tokio::task::JoinSet;
use url::Url;

use crate::catalog::{CODE_CATALOG_KEY_UNAVAILABLE, CatalogAccess};
use crate::secrets::CredentialKey;
use crate::{JobContext, JobError, adapters};

/// Error codes of failures on Starr's side (next to the adapter taxonomy).
pub const CODE_CREDENTIALS_UNREADABLE: &str = "credentials_unreadable";
pub const CODE_ADAPTER_UNKNOWN: &str = "adapter_unknown";
/// The key works, but its user is no admin in the service.
pub const CODE_KEY_NOT_ADMIN: &str = "key_not_admin";
/// The key works, but its user lacks rights, so Starr would see only part
/// of the service's libraries (Audiobookshelf: all libraries, all tags,
/// explicit content); the detail names the missing ones.
pub const CODE_KEY_RIGHTS_MISSING: &str = "key_rights_missing";

/// A failed check: taxonomy code, operator detail, version if one was seen.
pub(crate) struct Failure {
    pub(crate) code: &'static str,
    pub(crate) detail: String,
    version: Option<String>,
    /// The service was not reached, or its answer says nothing about key or
    /// version (starting up, a proxy's error page, too busy).
    no_answer: bool,
}

impl Failure {
    /// A failure on Starr's side (no service version involved).
    pub(crate) fn starr(code: &'static str, detail: String) -> Self {
        Self {
            code,
            detail,
            version: None,
            no_answer: false,
        }
    }
}

/// Whether `err` leaves open what is wrong, see [`Failure::no_answer`].
fn no_answer(err: &AdapterError) -> bool {
    match err {
        AdapterError::Transient(_)
        | AdapterError::Throttled { .. }
        | AdapterError::NotFound(_)
        | AdapterError::Unknown(_) => true,
        AdapterError::CredentialsInvalid
        | AdapterError::Rejected(_)
        | AdapterError::VersionUnsupported { .. } => false,
    }
}

impl From<AdapterError> for Failure {
    fn from(err: AdapterError) -> Self {
        let version = match &err {
            AdapterError::VersionUnsupported { found, .. } => Some(found.to_string()),
            _ => None,
        };
        Self {
            code: err.code(),
            no_answer: no_answer(&err),
            detail: err.to_string(),
            version,
        }
    }
}

impl From<starr_adapter_audiobookshelf::CheckError> for Failure {
    fn from(err: starr_adapter_audiobookshelf::CheckError) -> Self {
        use starr_adapter_audiobookshelf::CheckError;
        let version = err.version().map(|v| v.to_string());
        let code = match &err {
            CheckError::Adapter(adapter) => adapter.code(),
            CheckError::NotAdmin { .. } => CODE_KEY_NOT_ADMIN,
            CheckError::MissingRights { .. } => CODE_KEY_RIGHTS_MISSING,
        };
        Self {
            code,
            no_answer: matches!(&err, CheckError::Adapter(adapter) if no_answer(adapter)),
            detail: err.to_string(),
            version,
        }
    }
}

struct Success {
    version: String,
    capabilities: &'static [Capability],
}

/// The keys and client pools a job opens instances with.
#[derive(Clone, Copy)]
pub(crate) struct Openers<'a> {
    pub(crate) credentials: &'a CredentialKey,
    pub(crate) clients: &'a ClientPool,
    pub(crate) catalog: Option<&'a CatalogAccess>,
}

pub(crate) async fn check(ctx: &JobContext, openers: Openers<'_>) -> Result<Report, JobError> {
    let candidate = ctx
        .payload
        .get("candidate")
        .and_then(serde_json::Value::as_bool)
        .unwrap_or(false);
    if candidate && ctx.payload.get("instanceId").is_none() {
        return Err(JobError::Failed(
            "a candidate check needs instanceId".to_owned(),
        ));
    }
    let one = match ctx.payload.get("instanceId") {
        Some(id) => Some(
            id.as_i64()
                .ok_or_else(|| JobError::Failed("instanceId must be an integer".to_owned()))?,
        ),
        None => None,
    };
    // Starr's own second look: a failure counts only as the second in a row.
    let again = ctx.payload.get("again").is_some();
    let mut changed = 0;
    let items = match one {
        Some(id) if candidate => vec![check_candidate(ctx, openers, id).await?],
        Some(id) => check_current(ctx, openers, &[id], !again, &mut changed).await?,
        None => {
            let ids = ctx.db.service_ids().await?;
            check_current(ctx, openers, &ids, false, &mut changed).await?
        }
    };
    // 96 runs a day that found nothing new would bury everything else.
    ctx.db
        .delete_uneventful_runs(JobKind::ServicesCheck.name(), chrono::Utc::now() - RUN_KEPT)
        .await?;

    let (mut ok, mut failed, mut skipped) = (0u64, 0u64, 0u64);
    for item in &items {
        match item.outcome {
            ItemOutcome::Succeeded => ok += 1,
            ItemOutcome::Failed => failed += 1,
            ItemOutcome::Skipped => skipped += 1,
        }
    }

    let total = ok + failed + skipped;
    let expectation = if total == skipped {
        Expectation::NotApplicable
    } else if failed == 0 {
        Expectation::Met(format!("{ok} of {} instances reachable", ok + failed))
    } else {
        Expectation::Unmet(format!(
            "{failed} of {} instances failed the check",
            ok + failed
        ))
    };
    let mut report = Report::new(total, ok, failed, skipped, expectation)?
        .with_counter("checked", ok + failed)
        .with_counter("failed", failed);
    if !candidate {
        report = report.with_counter("changed", changed);
    }
    for item in items {
        report = report.with_item(item);
    }
    Ok(report)
}

/// How often one instance is re-probed when its URL or credential changed
/// while a probe ran. A pending check job for the instance is deduplicated
/// against this running one, so the re-check has to happen here.
const MAX_PROBES_PER_INSTANCE: usize = 3;

/// How long one probe may take, waiting for the service's rate limits
/// included. Less than a job may hold up the others.
const PROBE_LIMIT: Duration = Duration::from_secs(30);

/// How long a run that found nothing new stays at least.
const RUN_KEPT: chrono::TimeDelta = chrono::TimeDelta::minutes(5);

/// Unique key of a requested check of instance `id`.
#[must_use]
pub fn check_key(id: i64) -> String {
    format!("{}:{id}", JobKind::ServicesCheck.name())
}

/// Queue the check of all instances for now (or bring the scheduled one
/// forward).
pub(crate) async fn enqueue_check_of_all(db: &Database) -> Result<(), DbError> {
    let key = JobKind::ServicesCheck.unique_key();
    enqueue(db, &key, "{}", chrono::TimeDelta::zero()).await
}

/// Queue a check of instance `id` for now, because its libraries could not
/// be read: the check is what tells the admins, once, and not about a
/// restart. Not while it is known to fail: it is looked at anyway.
pub(crate) async fn check_unread(db: &Database, id: i64) -> Result<(), DbError> {
    let service = db.get_service(id).await?;
    if service.is_none_or(|s| s.failing_since.is_some()) {
        return Ok(());
    }
    // A key of its own: a check on request counts the first failure, too.
    let key = format!("{}:unread", check_key(id));
    let payload = serde_json::json!({ "instanceId": id, "again": true }).to_string();
    enqueue(db, &key, &payload, chrono::TimeDelta::zero()).await
}

async fn enqueue(
    db: &Database,
    key: &str,
    payload: &str,
    delay: chrono::TimeDelta,
) -> Result<(), DbError> {
    let kind = JobKind::ServicesCheck;
    let now = chrono::Utc::now();
    let job = NewJob {
        kind: kind.name(),
        payload,
        unique_key: Some(key),
        trigger: Trigger::Schedule,
        run_after: now + delay,
        max_attempts: kind.spec().max_attempts,
    };
    db.enqueue_job(&job, now).await?;
    Ok(())
}

/// A probe that ended: the connection it used, which probe of the instance
/// it was, and what it found.
type Probed = (ServiceConnection, usize, Result<Success, Failure>);

/// Check the connections in use of instances `ids`, side by side: each
/// result is stored as soon as it is there. `at_once`: every failure counts.
/// Adds to `changed` the instances that are different from before.
async fn check_current(
    ctx: &JobContext,
    openers: Openers<'_>,
    ids: &[i64],
    at_once: bool,
    changed: &mut u64,
) -> Result<Vec<ReportItem>, JobError> {
    let mut items = BTreeMap::new();
    let mut probes = JoinSet::new();
    for id in ids {
        if !begin_probe(ctx, openers, &mut probes, *id, 1).await? {
            let gone = skipped(format!("service {id}"), "removed before the check ran");
            items.insert(*id, gone);
        }
    }
    let mut broke_off = None;
    loop {
        let ended = tokio::select! {
            ended = probes.join_next() => ended,
            // Dropping the set ends the probes.
            () = ctx.cancel.cancelled() => return Err(JobError::Cancelled),
        };
        let (conn, probe, result) = match ended {
            None => break,
            Some(Ok(ended)) => ended,
            // The others still get their result.
            Some(Err(err)) => {
                broke_off = Some(err);
                continue;
            }
        };
        let id = conn.id;
        let target = format!("{} ({})", conn.name, conn.adapter_type);
        let Some(stored) = store(ctx, &conn, &result, at_once).await? else {
            // The result describes a connection that no longer exists.
            tracing::info!(
                service = id,
                "connection changed during the check; checking again"
            );
            if probe == MAX_PROBES_PER_INSTANCE {
                let restless = "the connection kept changing during the check";
                items.insert(id, skipped(target, restless));
            } else if !begin_probe(ctx, openers, &mut probes, id, probe + 1).await? {
                items.insert(id, skipped(target, "removed before the check ran"));
            }
            continue;
        };
        *changed += u64::from(stored.changed);
        if let Some(after) = stored.look_again {
            let payload = serde_json::json!({ "instanceId": id, "again": true }).to_string();
            // One per minute. Not the key of a check on request: this may be
            // such a look itself, and a running job holds its key; so one
            // due within the minute gets a key of its own.
            let due = (chrono::Utc::now() + after).timestamp();
            let key = if after < chrono::TimeDelta::minutes(1) {
                format!("{}:again:at:{due}", check_key(id))
            } else {
                format!("{}:again:{}", check_key(id), due / 60)
            };
            enqueue(&ctx.db, &key, &payload, after).await?;
        }
        items.insert(id, reported(id, target, result, stored));
    }
    match broke_off {
        Some(err) => Err(JobError::Failed(format!("a check broke off: {err}"))),
        None => Ok(items.into_values().collect()),
    }
}

fn skipped(target: String, detail: &str) -> ReportItem {
    ReportItem {
        target,
        outcome: ItemOutcome::Skipped,
        code: None,
        detail: Some(detail.to_owned()),
    }
}

/// Start probing instance `id` with its connection of now. `false` if there
/// is no such instance.
async fn begin_probe(
    ctx: &JobContext,
    openers: Openers<'_>,
    probes: &mut JoinSet<Probed>,
    id: i64,
    probe: usize,
) -> Result<bool, JobError> {
    let Some(conn) = ctx.db.service_connection(id).await? else {
        openers.clients.remove(id);
        return Ok(false);
    };
    let opened = instance_client(openers, &conn);
    probes.spawn(async move {
        let result = match opened {
            Ok((descriptor, client)) => {
                let answer = adapters::probe(&conn.adapter_type, client);
                match tokio::time::timeout(PROBE_LIMIT, answer).await {
                    Ok(Ok(report)) => Ok(Success {
                        version: report.version.to_string(),
                        capabilities: descriptor.capabilities,
                    }),
                    Ok(Err(failure)) => Err(failure),
                    Err(_) => Err(AdapterError::Transient(format!(
                        "no answer within {} seconds",
                        PROBE_LIMIT.as_secs()
                    ))
                    .into()),
                }
            }
            Err(failure) => Err(failure),
        };
        (conn, probe, result)
    });
    Ok(true)
}

/// Store what a probe found; `None` if `conn` is no longer the connection.
async fn store(
    ctx: &JobContext,
    conn: &ServiceConnection,
    result: &Result<Success, Failure>,
    at_once: bool,
) -> Result<Option<CheckStored>, DbError> {
    let caps: Vec<&str>;
    let outcome = match result {
        Ok(success) => {
            caps = success.capabilities.iter().map(|c| c.as_str()).collect();
            CheckOutcome::Ok {
                version: &success.version,
                capabilities: &caps,
            }
        }
        Err(failure) if failure.no_answer => CheckOutcome::NoAnswer {
            code: failure.code,
            at_once,
        },
        Err(failure) => CheckOutcome::Refused {
            code: failure.code,
            version: failure.version.as_deref(),
        },
    };
    ctx.db
        .record_service_check(conn, &outcome, chrono::Utc::now())
        .await
}

/// The line about instance `id` in the report (and the log).
fn reported(
    id: i64,
    target: String,
    result: Result<Success, Failure>,
    stored: CheckStored,
) -> ReportItem {
    match result {
        Ok(success) => {
            tracing::debug!(service = id, version = %success.version, "service check succeeded");
            ReportItem {
                target,
                outcome: ItemOutcome::Succeeded,
                code: None,
                detail: Some(format!("version {}", success.version)),
            }
        }
        Err(failure) => {
            tracing::warn!(service = id, code = failure.code, detail = %failure.detail, "service check failed");
            let detail = if stored.look_again.is_some() {
                format!("{}; checked again soon", failure.detail)
            } else {
                failure.detail
            };
            ReportItem {
                target,
                outcome: ItemOutcome::Failed,
                code: Some(failure.code.to_owned()),
                detail: Some(detail),
            }
        }
    }
}

/// Check the waiting candidate of instance `id`. Success applies it (one
/// transaction) and, for a source, queues the lists read from it; failure
/// keeps the current connection and marks the candidate with the error.
/// A candidate replaced during the check is checked again.
async fn check_candidate(
    ctx: &JobContext,
    openers: Openers<'_>,
    id: i64,
) -> Result<ReportItem, JobError> {
    let mut target = format!("service {id}");
    for _ in 0..MAX_PROBES_PER_INSTANCE {
        let Some(candidate) = ctx.db.service_candidate(id).await? else {
            return Ok(ReportItem {
                target,
                outcome: ItemOutcome::Skipped,
                code: None,
                detail: Some("no change waits to be checked".to_owned()),
            });
        };
        let conn = &candidate.connection;
        target = format!("{} ({})", conn.name, conn.adapter_type);
        let result = tokio::select! {
            result = probe_candidate(openers, conn) => result,
            () = ctx.cancel.cancelled() => return Err(JobError::Cancelled),
        };
        let stored = match &result {
            Ok(success) => {
                let caps: Vec<&str> = success.capabilities.iter().map(|c| c.as_str()).collect();
                let applied = ctx
                    .db
                    .apply_service_candidate(
                        &candidate,
                        &success.version,
                        &caps,
                        chrono::Utc::now(),
                    )
                    .await?;
                if applied {
                    after_candidate_applied(ctx, &candidate).await;
                }
                applied
            }
            Err(failure) => {
                ctx.db
                    .record_candidate_failure(&candidate, failure.code)
                    .await?
            }
        };
        // A change saved while this check ran is handed this (running) job
        // by the queue's dedup: check it too, or it would wait forever.
        let replaced = ctx
            .db
            .service_candidate(id)
            .await?
            .is_some_and(|next| next != candidate);
        if !stored || replaced {
            tracing::info!(
                service = id,
                "the change was replaced during the check; checking again"
            );
            continue;
        }
        return Ok(match result {
            Ok(success) => {
                tracing::info!(service = id, version = %success.version, "change checked and applied");
                ReportItem {
                    target,
                    outcome: ItemOutcome::Succeeded,
                    code: None,
                    detail: Some(format!("version {}; change applied", success.version)),
                }
            }
            Err(failure) => {
                tracing::warn!(service = id, code = failure.code, detail = %failure.detail, "change not applied: its check failed");
                ReportItem {
                    target,
                    outcome: ItemOutcome::Failed,
                    code: Some(failure.code.to_owned()),
                    detail: Some(format!("not applied: {}", failure.detail)),
                }
            }
        });
    }
    Ok(ReportItem {
        target,
        outcome: ItemOutcome::Skipped,
        code: None,
        detail: Some("the change kept being replaced during the check".to_owned()),
    })
}

/// Audit the applied change and, for a source, read its lists again so
/// the settings of its categories are checked against the connection now
/// in use. Both follow the committed change: a failure is logged, never
/// retried (a retry would find no candidate).
async fn after_candidate_applied(ctx: &JobContext, candidate: &CandidateConnection) {
    let conn = &candidate.connection;
    let details = serde_json::json!({
        "id": conn.id,
        "baseUrl": candidate.changes_base_url().then_some(&conn.base_url),
    })
    .to_string();
    let entry = AuditEntry {
        actor_kind: ActorKind::System,
        actor_name: None,
        action: "services.change_applied",
        target: Some(&conn.name),
        details: Some(&details),
    };
    if let Err(err) = ctx.db.audit(&entry, chrono::Utc::now()).await {
        tracing::error!(service = conn.id, error = %err, "change applied but audit entry not written");
    }
    let is_source = match ctx.db.list_roles(None).await {
        Ok(roles) => roles
            .iter()
            .any(|r| r.kind == RoleKind::Source && r.service_instance_id == conn.id),
        Err(err) => {
            tracing::warn!(service = conn.id, error = %err, "change applied but its roles could not be read");
            false
        }
    };
    if is_source && let Err(err) = crate::sources::enqueue_lists(&ctx.db, conn.id).await {
        tracing::warn!(service = conn.id, error = %err, "queueing the source lists read failed");
    }
}

/// Probe a candidate with a client of its own: the shared client of the
/// instance stays the one of the current connection.
async fn probe_candidate(
    openers: Openers<'_>,
    conn: &ServiceConnection,
) -> Result<Success, Failure> {
    let scratch = ClientPool::new();
    let (descriptor, client) = client_in(openers, conn, Some(&scratch))?;
    let report = adapters::probe(&conn.adapter_type, client).await?;
    Ok(Success {
        version: report.version.to_string(),
        capabilities: descriptor.capabilities,
    })
}

/// The shared client of an instance (one rate limiter per instance, rebuilt
/// when URL or credential change), with its adapter's descriptor. The
/// credential is opened with the key of its class: service credentials
/// with the worker's key, catalog tokens with the web key.
pub(crate) fn instance_client(
    openers: Openers<'_>,
    conn: &ServiceConnection,
) -> Result<(&'static AdapterDescriptor, ServiceClient), Failure> {
    client_in(openers, conn, None)
}

/// [`instance_client`], from `scratch` instead of the shared pools if given.
fn client_in(
    openers: Openers<'_>,
    conn: &ServiceConnection,
    scratch: Option<&ClientPool>,
) -> Result<(&'static AdapterDescriptor, ServiceClient), Failure> {
    let clients = scratch.unwrap_or(openers.clients);
    match conn.credential.class {
        SecretClass::ServiceCredential => build_client(clients, conn, FULL_SHARE, || {
            openers.credentials.open(&conn.credential).map_err(|err| {
                Failure::starr(
                    CODE_CREDENTIALS_UNREADABLE,
                    format!("the stored credential cannot be opened: {err}"),
                )
            })
        }),
        SecretClass::CatalogReadToken => match openers.catalog {
            Some(catalog) => catalog.client_in(scratch, conn),
            None => Err(Failure::starr(
                CODE_CATALOG_KEY_UNAVAILABLE,
                "this worker has no usable web key yet to open catalog tokens; it looks again before every job. If this stays, mount web.key into it (read-only)".to_owned(),
            )),
        },
    }
}

/// A process that holds the whole budget of the services it talks to.
pub const FULL_SHARE: u32 = 100;

/// The client of `conn` from `clients`, built with the credential `open`
/// returns, in a process holding `percent` of the host's budget for it.
pub(crate) fn build_client(
    clients: &ClientPool,
    conn: &ServiceConnection,
    percent: u32,
    open: impl FnOnce() -> Result<SecretString, Failure>,
) -> Result<(&'static AdapterDescriptor, ServiceClient), Failure> {
    let (Some(descriptor), Some(auth)) = (
        adapters::descriptor(&conn.adapter_type),
        adapters::auth(&conn.adapter_type),
    ) else {
        return Err(Failure::starr(
            CODE_ADAPTER_UNKNOWN,
            format!("this Starr build has no adapter {:?}", conn.adapter_type),
        ));
    };
    let credential: SecretString = open()?;
    let base_url = Url::parse(&conn.base_url).map_err(|err| {
        Failure::from(AdapterError::Unknown(format!(
            "stored base URL is invalid: {err}"
        )))
    })?;

    let mut fingerprint = conn.base_url.as_bytes().to_vec();
    fingerprint.push(0);
    fingerprint.extend_from_slice(&conn.credential.ciphertext);
    let client = clients.get_or_build(conn.id, &fingerprint, || {
        let options = adapters::client_options(descriptor, &base_url, percent);
        ServiceClient::with_options(
            descriptor,
            Endpoint {
                base_url,
                auth,
                credential,
            },
            options,
        )
    })?;
    Ok((descriptor, client))
}
