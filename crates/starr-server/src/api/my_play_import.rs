//! Importing a member's past plays: `/api/v1/me/plays/import`. They upload
//! Spotify's extended streaming history, Starr checks it and says what is in
//! it, and only when they confirm the job `listening.import` writes it into
//! their history. The other way, from an account on a music server, starts in
//! [`super::my_play_servers`]; from then on it is an import like this one.
//!
//! Only for the member, like [`super::my_plays`]. Where the import stands is
//! in the database, so any device sees it. Nothing here logs what a file
//! says.

use std::collections::HashMap;
use std::future::poll_fn;
use std::io::ErrorKind;
use std::pin::Pin;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use axum::Json;
use axum::body::{Body, Bytes, HttpBody};
use axum::extract::{Query, Request, State};
use axum::http::StatusCode;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use starr_core::jobs::{JobKind, Trigger};
use starr_core::plays::{ImportFailure, LeftOut};
use starr_db::jobs::NewJob;
use starr_db::play_imports::{Ended, ImportSource, ImportState, Offered, PlayImport};
use starr_worker::play_uploads::{PlayUploads, Upload};
use starr_worker::spotify::{self, ReadError};
use tokio::io::AsyncWriteExt;
use tokio::sync::Semaphore;
use utoipa::{IntoParams, ToSchema};

use super::common;
use super::error::{ApiError, ErrorBody};
use crate::AppState;
use crate::auth::MemberSession;

/// The largest upload. The ZIP of fifteen years has some 20 MB; unpacked,
/// as some browsers leave it, a history comes to a few hundred, and no more
/// JSON than this is read anyway.
const MAX_UPLOAD_BYTES: u64 = 1024 * 1024 * 1024;

/// An upload from which nothing arrives for this long is broken off.
const UPLOAD_IDLE: Duration = Duration::from_secs(60);

/// The longest an upload may take: 1 GiB at 400 kbit/s.
const UPLOAD_TIME: Duration = Duration::from_hours(6);

/// The most all members' uploads take up together, unconfirmed ones
/// included: they share the disk with the database.
const MAX_STORED_BYTES: u64 = 4 * 1024 * 1024 * 1024;

/// How much arrives between two looks at what is stored.
const STORED_CHECK_BYTES: u64 = 16 * 1024 * 1024;

/// Uploads checked at the same time, over all members; others wait. Each
/// takes one core for seconds.
const MAX_CHECKS: usize = 2;

/// The uploads being received and checked by this process.
#[derive(Debug)]
pub(crate) struct PlayImports {
    uploads: PlayUploads,
    checks: Semaphore,
    /// Members with an upload in progress: one each, or one member could
    /// fill the disk.
    uploading: Uploading,
}

/// The members with an upload in progress, and whether they deleted their
/// plays since it began: then it must not be recorded any more.
type Uploading = Arc<Mutex<HashMap<i64, bool>>>;

/// A member's one upload in progress; over when dropped.
struct Slot {
    member: i64,
    uploading: Uploading,
}

impl Slot {
    fn is_discarded(&self) -> bool {
        let uploading = self
            .uploading
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        uploading.get(&self.member).copied().unwrap_or_default()
    }
}

impl Drop for Slot {
    fn drop(&mut self) {
        self.uploading
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(&self.member);
    }
}

impl PlayImports {
    pub(crate) fn new(uploads: PlayUploads) -> Self {
        Self {
            uploads,
            checks: Semaphore::new(MAX_CHECKS),
            uploading: Arc::default(),
        }
    }

    fn begin(&self, member: i64) -> Option<Slot> {
        let mut uploading = self
            .uploading
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if uploading.contains_key(&member) {
            return None;
        }
        uploading.insert(member, false);
        Some(Slot {
            member,
            uploading: Arc::clone(&self.uploading),
        })
    }

    fn discard(&self, member: i64) {
        let mut uploading = self
            .uploading
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if let Some(discarded) = uploading.get_mut(&member) {
            *discarded = true;
        }
    }
}

/// Where an import stands.
#[derive(Debug, Clone, Copy, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum PlayImportState {
    /// Checked; nothing is imported until the member confirms. Deleted
    /// after a day.
    Checked,
    /// Confirmed, or asked for from a music server; starts in a moment.
    Waiting,
    /// Being imported; `processed` tells how far.
    Running,
    /// Finished; `result` tells what became of the plays.
    Done,
    /// It could not be imported; `failure` may tell why. Plays imported until
    /// then stay; importing again adds none of them twice.
    Failed,
}

impl From<ImportState> for PlayImportState {
    fn from(state: ImportState) -> Self {
        match state {
            ImportState::Checked => Self::Checked,
            ImportState::Waiting => Self::Waiting,
            ImportState::Running => Self::Running,
            ImportState::Done => Self::Done,
            ImportState::Failed => Self::Failed,
        }
    }
}

/// Where the plays come from.
#[derive(Debug, Clone, Copy, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum PlayImportSource {
    /// An uploaded file.
    Spotify,
    /// An account on a music server; `service` names it.
    MusicServer,
    /// One this version of Starr does not know.
    Unknown,
}

impl From<ImportSource> for PlayImportSource {
    fn from(source: ImportSource) -> Self {
        match source {
            ImportSource::Spotify => Self::Spotify,
            ImportSource::MusicServer => Self::MusicServer,
            ImportSource::Unknown => Self::Unknown,
        }
    }
}

/// Why an import from a music server failed. In every case the password is
/// gone and has to be entered again.
#[derive(Debug, Clone, Copy, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum PlayImportFailure {
    /// The server refused user name or password.
    WrongLogin,
    /// The server takes no logins for a moment, after too many from anyone.
    /// This says nothing about the password: try again in a few minutes.
    LoginLocked,
    /// The server did not answer, also not after several tries.
    Unreachable,
    /// The server is too old to hand out its history.
    TooOld,
    /// The server has no plays of this account: nothing was played with it,
    /// or the server's history is switched off. It does not tell which.
    NoPlays,
    /// Starr was interrupted after it had used the password, needed more
    /// than an hour, could not begin within an hour, or the admin moved the
    /// server to another address meanwhile.
    Interrupted,
    /// The server did not answer as expected, or its history kept changing
    /// while it was read.
    UnexpectedAnswer,
}

impl From<ImportFailure> for PlayImportFailure {
    fn from(failure: ImportFailure) -> Self {
        match failure {
            ImportFailure::WrongLogin => Self::WrongLogin,
            ImportFailure::LoginLocked => Self::LoginLocked,
            ImportFailure::Unreachable => Self::Unreachable,
            ImportFailure::TooOld => Self::TooOld,
            ImportFailure::NoPlays => Self::NoPlays,
            ImportFailure::Interrupted => Self::Interrupted,
            ImportFailure::UnexpectedAnswer => Self::UnexpectedAnswer,
        }
    }
}

/// The music server an import reads.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PlayImportService {
    id: i64,
    /// As the admin named it.
    name: String,
}

/// Entries of the file that are not imported, each counted once.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PlaysLeftOut {
    /// Heard in a private session.
    private_session: u64,
    /// Podcasts, audiobooks and videos.
    not_music: u64,
    /// Without a usable time, artist or title.
    incomplete: u64,
    /// Skipped before anything was heard.
    not_heard: u64,
}

impl From<LeftOut> for PlaysLeftOut {
    fn from(left_out: LeftOut) -> Self {
        Self {
            private_session: left_out.private_session,
            not_music: left_out.not_music,
            incomplete: left_out.incomplete,
            not_heard: left_out.not_heard,
        }
    }
}

/// What became of the plays. The four add up to `plays`.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PlayImportResult {
    added: u64,
    /// In the history before, or twice in the source.
    already_there: u64,
    /// No room: a history holds 1,000,000 plays. The oldest are left out;
    /// from a music server, those it recorded first.
    not_stored: u64,
    /// Plays from a music server Starr can't read: mostly the song was
    /// deleted there or the account can't see it any more, rarely it has no
    /// artist or title or the time is impossible. Always 0 for a file.
    unreadable: u64,
}

/// A member's import of past plays.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PlayImportInfo {
    /// Names this upload when confirming it.
    id: i64,
    state: PlayImportState,
    source: PlayImportSource,
    /// The music server; `null` for a file, or if it was removed from Starr.
    service: Option<PlayImportService>,
    /// With `failed`, if there is more to say than that. Always `null` for a
    /// file.
    failure: Option<PlayImportFailure>,
    /// When the file was uploaded, or the password of the music server
    /// entered.
    uploaded_at: DateTime<Utc>,
    /// When it was done or failed.
    finished_at: Option<DateTime<Utc>>,
    /// Plays in the file that can be imported, short ones included. From a
    /// music server: all it recorded for the account, 0 until Starr has
    /// logged in.
    plays: u64,
    /// Those of `plays` heard for less than 30 seconds.
    short_plays: u64,
    /// This and `lastPlayedAt`: from a music server, the period read so far.
    first_played_at: Option<DateTime<Utc>>,
    last_played_at: Option<DateTime<Utc>>,
    left_out: PlaysLeftOut,
    /// How many of `plays` were looked at so far. Starts over after an
    /// interruption.
    processed: u64,
    /// Only once the import is done.
    result: Option<PlayImportResult>,
}

impl PlayImportInfo {
    /// `import`, with the name of its music server.
    pub(super) async fn of(state: &AppState, import: PlayImport) -> Result<Self, ApiError> {
        let service = match import.service_id {
            Some(id) => state.db.get_service(id).await?,
            None => None,
        };
        Ok(Self {
            id: import.id,
            state: import.state.into(),
            source: import.source.into(),
            service: service.map(|service| PlayImportService {
                id: service.id,
                name: service.name,
            }),
            failure: import.failure.map(Into::into),
            uploaded_at: import.created_at,
            finished_at: import.finished_at,
            plays: import.summary.plays,
            short_plays: import.summary.short_plays,
            first_played_at: import.summary.first_played_at,
            last_played_at: import.summary.last_played_at,
            left_out: import.summary.left_out.into(),
            processed: import.processed,
            result: (import.state == ImportState::Done).then(|| PlayImportResult {
                added: import.added,
                already_there: import.already_there(),
                not_stored: import.not_stored,
                unreadable: import.unreadable,
            }),
        })
    }
}

/// The member's import, if there is one.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct MyPlayImport {
    import: Option<PlayImportInfo>,
}

/// The bytes of a file.
#[derive(ToSchema)]
#[schema(value_type = String, format = Binary)]
#[expect(dead_code, reason = "only describes the request body")]
pub struct HistoryFile(Vec<u8>);

/// Which upload the member confirms.
#[derive(Debug, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ConfirmPlayImport {
    /// The `id` the summary came with.
    id: i64,
}

/// Which import to end.
#[derive(Debug, Deserialize, IntoParams)]
#[serde(rename_all = "camelCase")]
#[into_params(parameter_in = Query)]
pub struct EndPlayImport {
    /// Only the import with this `id`, not one that took its place
    /// meanwhile. Without it: whichever there is.
    id: Option<i64>,
    /// With `id`: only while it waits for confirmation. For discarding an
    /// upload, which must not end an import confirmed on another device.
    #[serde(default)]
    unconfirmed: bool,
}

/// The logged-in member's import of past plays: an upload waiting for their
/// confirmation, one being imported, or the result of the last one, be it
/// from a file or from a music server. Cheap
/// enough to ask every second or two while it runs.
#[utoipa::path(get, path = "/api/v1/me/plays/import", tag = "me",
    responses(
        (status = 200, body = MyPlayImport),
        (status = 401, description = "`auth.unauthenticated`", body = ErrorBody),
        (status = 403, description = "`auth.forbidden` (admin session)", body = ErrorBody),
    ))]
pub async fn get_play_import(
    MemberSession(session): MemberSession,
    State(state): State<AppState>,
) -> Result<Json<MyPlayImport>, ApiError> {
    let import = match state.db.play_import(session.subject.id).await? {
        Some(import) => Some(PlayImportInfo::of(&state, import).await?),
        None => None,
    };
    Ok(Json(MyPlayImport { import }))
}

/// Upload Spotify's extended streaming history and have it checked. The
/// body is the file itself: the ZIP as it came, or its JSON files one after
/// the other in one body (`new Blob(files)`). At most 1 GiB, packed or not.
///
/// Nothing is imported yet. The answer says what is in the file; it replaces
/// an earlier upload and the result of an earlier import. A refused file
/// changes nothing.
#[utoipa::path(post, path = "/api/v1/me/plays/import", tag = "me",
    request_body(content = HistoryFile, content_type = "application/octet-stream"),
    responses(
        (status = 201, body = PlayImportInfo),
        (status = 401, description = "`auth.unauthenticated`", body = ErrorBody),
        (status = 403, description = "`auth.forbidden` (admin session)", body = ErrorBody),
        (status = 404, body = ErrorBody, description = "`plays.import_not_found` (the member deleted their plays meanwhile)"),
        (status = 409, body = ErrorBody, description = "`plays.import_under_way` (one is waiting or running), `plays.import_uploading` (another upload of this member is still arriving)"),
        (status = 413, body = ErrorBody, description = "`plays.import_too_large`"),
        (status = 422, body = ErrorBody, description = "`plays.import_wrong_package` (Spotify's account data, which covers one year, instead of the extended history), `plays.import_unreadable` (damaged, or no Spotify history), `plays.import_encrypted`, `plays.import_empty` (an extended history in which every entry is left out), `plays.import_interrupted` (the upload broke off)"),
        (status = 503, body = ErrorBody, description = "`plays.import_no_space` (Starr's disk is full, or all members' uploads together would take up more than 4 GiB), `plays.import_unavailable`"),
    ))]
pub async fn upload_play_import(
    MemberSession(session): MemberSession,
    State(state): State<AppState>,
    req: Request,
) -> Result<(StatusCode, Json<PlayImportInfo>), ApiError> {
    const UNDER_WAY: ApiError = ApiError::Conflict("plays.import_under_way");
    let imports = imports(&state)?;
    let member = session.subject.id;
    let slot = imports
        .begin(member)
        .ok_or(ApiError::Conflict("plays.import_uploading"))?;
    // Before the body is read, and again when the upload is recorded.
    let current = state.db.play_import(member).await?;
    if current.is_some_and(|import| import.state.is_under_way()) {
        return Err(UNDER_WAY);
    }
    let limits = UploadLimits {
        upload: MAX_UPLOAD_BYTES,
        stored: MAX_STORED_BYTES,
    };
    let receiving = receive(&imports.uploads, req.into_body(), limits);
    let upload = tokio::time::timeout(UPLOAD_TIME, receiving)
        .await
        .map_err(|_| ApiError::Validation("plays.import_interrupted"))??;
    // The file is complete: it is checked and recorded even if the browser
    // does not wait for the answer.
    tokio::spawn(async move {
        let _permit = imports
            .checks
            .acquire()
            .await
            .map_err(|_| ApiError::Internal)?;
        let now = state.clock.now();
        let file = upload.open().map_err(|err| storage_error(&err))?;
        let summary = tokio::task::spawn_blocking(move || spotify::check(file, now))
            .await
            .map_err(|_| {
                // Its message could quote the file.
                tracing::error!("checking an upload of past plays panicked");
                ApiError::Internal
            })?
            .map_err(read_error)?;
        match state
            .db
            .offer_play_import(member, upload.name(), &summary, now)
            .await?
        {
            Offered::Stored { import, replaced } => {
                if let Some(file) = replaced {
                    imports.uploads.delete(&file);
                }
                // Looked at only now: a member who deletes their plays first
                // sets this and then ends the recorded import, so one of the
                // two sees the other.
                if slot.is_discarded() {
                    state
                        .db
                        .end_this_play_import(member, import.id, false)
                        .await?;
                    return Err(ApiError::NotFound("plays.import_not_found"));
                }
                upload.keep();
                let info = PlayImportInfo::of(&state, *import).await?;
                Ok((StatusCode::CREATED, Json(info)))
            }
            Offered::UnderWay => Err(UNDER_WAY),
            Offered::MemberInactive => Err(ApiError::Unauthenticated),
        }
    })
    .await?
}

/// Import the uploaded plays in the background. The member no longer waits
/// for Spotify (`spotifyRequestedAt`). Confirming the same upload again
/// changes nothing and answers with how far it is.
#[utoipa::path(post, path = "/api/v1/me/plays/import/confirm", tag = "me",
    request_body = ConfirmPlayImport,
    responses(
        (status = 202, body = PlayImportInfo),
        (status = 401, description = "`auth.unauthenticated`", body = ErrorBody),
        (status = 403, description = "`auth.forbidden` (admin session)", body = ErrorBody),
        (status = 404, body = ErrorBody, description = "`plays.import_not_found` (discarded, expired after a day, or replaced by another upload)"),
    ))]
pub async fn confirm_play_import(
    MemberSession(session): MemberSession,
    State(state): State<AppState>,
    Json(body): Json<ConfirmPlayImport>,
) -> Result<(StatusCode, Json<PlayImportInfo>), ApiError> {
    let member = session.subject.id;
    // A task of its own: leaving the page must not stop it half way.
    tokio::spawn(async move {
        let (import, confirmed) = state
            .db
            .confirm_play_import(member, body.id)
            .await?
            .ok_or(ApiError::NotFound("plays.import_not_found"))?;
        if confirmed {
            common::audit_session(&state, &session, "plays.import_confirmed", None, None).await?;
        }
        if import.state == ImportState::Waiting {
            enqueue(&state).await?;
        }
        let info = PlayImportInfo::of(&state, import).await?;
        Ok((StatusCode::ACCEPTED, Json(info)))
    })
    .await?
}

/// End the import wherever it stands: one that waits or runs adds nothing
/// more, an uploaded file is deleted without being imported, a password not
/// used yet is deleted, and the result of a finished import is put away.
/// Plays in the history stay, those this import added until then included.
/// Doing it again changes nothing.
#[utoipa::path(delete, path = "/api/v1/me/plays/import", tag = "me",
    params(EndPlayImport),
    responses(
        (status = 204, description = "This import is over"),
        (status = 401, description = "`auth.unauthenticated`", body = ErrorBody),
        (status = 403, description = "`auth.forbidden` (admin session)", body = ErrorBody),
        (status = 409, body = ErrorBody, description = "`plays.import_under_way` (with `unconfirmed`: it was confirmed meanwhile)"),
    ))]
pub async fn end_play_import(
    MemberSession(session): MemberSession,
    State(state): State<AppState>,
    Query(which): Query<EndPlayImport>,
) -> Result<StatusCode, ApiError> {
    let member = session.subject.id;
    let file = match which.id {
        None => state.db.end_play_import(member).await?,
        Some(id) => {
            let ended = state
                .db
                .end_this_play_import(member, id, which.unconfirmed)
                .await?;
            match ended {
                Ended::Gone(file) => file,
                Ended::UnderWay => return Err(ApiError::Conflict("plays.import_under_way")),
            }
        }
    };
    delete_upload(&state, file);
    Ok(StatusCode::NO_CONTENT)
}

fn imports(state: &AppState) -> Result<Arc<PlayImports>, ApiError> {
    state
        .play_imports
        .clone()
        .ok_or(ApiError::Unavailable("plays.import_unavailable"))
}

/// Delete the file of an import that is gone; housekeeping would, too.
pub(super) fn delete_upload(state: &AppState, file: Option<String>) {
    if let (Some(imports), Some(file)) = (&state.play_imports, file) {
        imports.uploads.delete(&file);
    }
}

/// The member deletes their plays: an upload still arriving or being checked
/// must not be recorded afterwards.
pub(super) fn discard_upload_in_progress(state: &AppState, member: i64) {
    if let Some(imports) = &state.play_imports {
        imports.discard(member);
    }
}

pub(super) async fn enqueue(state: &AppState) -> Result<(), ApiError> {
    let kind = JobKind::ListeningImport;
    let now = Utc::now();
    state
        .db
        .enqueue_job(
            &NewJob {
                kind: kind.name(),
                payload: "{}",
                unique_key: Some(&kind.unique_key()),
                trigger: Trigger::Manual,
                run_after: now,
                max_attempts: kind.spec().max_attempts,
            },
            now,
        )
        .await?;
    state.wake.notify_one();
    Ok(())
}

fn read_error(err: ReadError) -> ApiError {
    match err {
        ReadError::WrongPackage => ApiError::Validation("plays.import_wrong_package"),
        ReadError::Unreadable => ApiError::Validation("plays.import_unreadable"),
        ReadError::Encrypted => ApiError::Validation("plays.import_encrypted"),
        ReadError::Empty => ApiError::Validation("plays.import_empty"),
        ReadError::TooLarge => ApiError::TooLarge("plays.import_too_large"),
        ReadError::Io(err) => storage_error(&err),
        ReadError::Stopped => ApiError::Internal,
    }
}

fn storage_error(err: &std::io::Error) -> ApiError {
    tracing::error!(error = %err, "storing an upload of past plays failed");
    match err.kind() {
        ErrorKind::StorageFull | ErrorKind::QuotaExceeded => {
            ApiError::Unavailable("plays.import_no_space")
        }
        _ => ApiError::Internal,
    }
}

/// In bytes.
#[derive(Clone, Copy)]
struct UploadLimits {
    upload: u64,
    /// All uploads together.
    stored: u64,
}

/// Write the body to a new upload as it arrives. The upload is gone again
/// if this fails or is dropped, as when the client hangs up.
async fn receive(
    uploads: &PlayUploads,
    mut body: Body,
    limits: UploadLimits,
) -> Result<Upload, ApiError> {
    const TOO_LARGE: ApiError = ApiError::TooLarge("plays.import_too_large");
    const NO_SPACE: ApiError = ApiError::Unavailable("plays.import_no_space");
    let declared = body.size_hint().lower();
    if declared > limits.upload {
        return Err(TOO_LARGE);
    }
    let (upload, file) = uploads.create().map_err(|err| storage_error(&err))?;
    let mut file = tokio::fs::File::from_std(file);
    let stored = || uploads.total_bytes().map_err(|err| storage_error(&err));
    if stored()? + declared > limits.stored {
        return Err(NO_SPACE);
    }
    let mut received = 0;
    let mut look_at = STORED_CHECK_BYTES;
    while let Some(bytes) = next_bytes(&mut body).await? {
        received += bytes.len() as u64;
        if received > limits.upload {
            return Err(TOO_LARGE);
        }
        file.write_all(&bytes)
            .await
            .map_err(|err| storage_error(&err))?;
        if received >= look_at {
            look_at = received + STORED_CHECK_BYTES;
            if stored()? > limits.stored {
                return Err(NO_SPACE);
            }
        }
    }
    file.flush().await.map_err(|err| storage_error(&err))?;
    Ok(upload)
}

/// The next piece of the body, `None` at its end.
async fn next_bytes(body: &mut Body) -> Result<Option<Bytes>, ApiError> {
    const INTERRUPTED: ApiError = ApiError::Validation("plays.import_interrupted");
    loop {
        let frame = poll_fn(|cx| Pin::new(&mut *body).poll_frame(cx));
        match tokio::time::timeout(UPLOAD_IDLE, frame).await {
            Ok(None) => return Ok(None),
            Ok(Some(Ok(frame))) => {
                // Anything but data is a trailer, of no interest here.
                if let Ok(bytes) = frame.into_data() {
                    return Ok(Some(bytes));
                }
            }
            Ok(Some(Err(_))) | Err(_) => return Err(INTERRUPTED),
        }
    }
}

#[cfg(test)]
mod tests {
    use http_body_util::channel::Channel;

    use super::*;

    fn files(dir: &std::path::Path) -> usize {
        std::fs::read_dir(dir).map_or(0, Iterator::count)
    }

    #[tokio::test]
    async fn an_upload_is_stored_whole_or_not_at_all() {
        let dir = std::env::temp_dir().join(format!("starr-receive-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let uploads = PlayUploads::new(dir.clone());
        let piece = Bytes::from_static(b"0123456789");
        let limits = UploadLimits {
            upload: 20,
            stored: 30,
        };

        // No length declared, as with a chunked request: counted.
        for (pieces, fits) in [(2, true), (3, false)] {
            let (mut sender, body) = Channel::<Bytes>::new(4);
            for _ in 0..pieces {
                sender.send_data(piece.clone()).await.unwrap();
            }
            drop(sender);
            let received = receive(&uploads, Body::new(body), limits).await;
            assert_eq!(files(&dir), usize::from(fits));
            match received {
                Ok(upload) => {
                    let content = std::io::read_to_string(upload.open().unwrap()).unwrap();
                    assert_eq!(content, "01234567890123456789");
                }
                Err(err) => assert_eq!(err, ApiError::TooLarge("plays.import_too_large")),
            }
        }
        // A declared length is refused before anything is written.
        let received = receive(&uploads, Body::from(vec![0; 21]), limits).await;
        assert_eq!(
            received.unwrap_err().status(),
            StatusCode::PAYLOAD_TOO_LARGE
        );

        // The connection breaks, or the request is dropped half way.
        let (mut sender, body) = Channel::<Bytes, std::io::Error>::new(4);
        sender.send_data(piece.clone()).await.unwrap();
        sender.abort(std::io::Error::other("gone"));
        let received = receive(&uploads, Body::new(body), limits).await;
        assert_eq!(
            received.unwrap_err(),
            ApiError::Validation("plays.import_interrupted")
        );
        let (mut sender, body) = Channel::<Bytes>::new(4);
        sender.send_data(piece).await.unwrap();
        let half = receive(&uploads, Body::new(body), limits);
        assert!(
            tokio::time::timeout(Duration::from_millis(50), half)
                .await
                .is_err()
        );
        assert_eq!(files(&dir), 0);

        // What others stored counts, too.
        let first = receive(&uploads, Body::from(vec![0; 20]), limits).await;
        let second = receive(&uploads, Body::from(vec![0; 11]), limits).await;
        assert_eq!(
            second.unwrap_err(),
            ApiError::Unavailable("plays.import_no_space")
        );
        assert_eq!(files(&dir), 1);
        drop(first);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_member_has_one_upload_at_a_time() {
        let imports = PlayImports::new(PlayUploads::new("unused".into()));
        let mia = imports.begin(1);
        assert!(mia.is_some());
        assert!(imports.begin(1).is_none());
        assert!(imports.begin(2).is_some());
        drop(mia);
        assert!(imports.begin(1).is_some());
    }
}
