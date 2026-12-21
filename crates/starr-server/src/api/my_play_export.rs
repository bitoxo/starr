//! `GET /api/v1/me/plays/export`: the logged-in member's whole listening
//! history as one JSON file.
//!
//! A history can hold a million plays, so the file is written while it is
//! sent: one page in memory, read when the client has taken the one before.
//! By then the status line is long gone. If something goes wrong half way,
//! the connection is broken off instead of ended, which the client sees as a
//! failed download; and what did arrive lacks the closing brackets, so no
//! JSON reader takes it for a complete history either. HTTP/1.0, which some
//! proxies speak to Starr, knows no broken-off response: there only the
//! missing brackets tell.
//!
//! A member has one export at a time: reading a whole history is the
//! heaviest thing a member can ask of the database.

use std::collections::HashSet;
use std::io;
use std::pin::Pin;
use std::sync::{Arc, Mutex, PoisonError};
use std::task::{Context, Poll, ready};

use axum::body::{Body, Bytes};
use axum::extract::State;
use axum::http::header;
use axum::response::{IntoResponse, Response};
use serde::Serialize;
use starr_db::play_export::StoredPlay;
use starr_db::plays::PlaySource;
use starr_db::{Database, DbError};
use tokio::io::{AsyncRead, ReadBuf};
use tokio::sync::mpsc;
use tokio_util::io::ReaderStream;

use super::error::{ApiError, ErrorBody};
use crate::AppState;
use crate::auth::MemberSession;

/// Plays read and sent at a time, about half a megabyte.
const PAGE: u32 = 1_000;

/// Bytes handed to the connection at a time.
const CHUNK: usize = 64 * 1024;

/// When to try again while an export runs, in seconds.
const RETRY_AFTER: u32 = 60;

const START: &str = "{\"listen_type\":\"import\",\"payload\":[";
const END: &str = "\n]}\n";

/// One play in the shape `ListenBrainz` documents for a listen
/// (<https://listenbrainz.readthedocs.io/en/latest/users/json.html>). What
/// is not known is left out, as it asks.
#[derive(Serialize)]
struct Listen<'a> {
    listened_at: i64,
    track_metadata: TrackMetadata<'a>,
}

#[derive(Serialize)]
struct TrackMetadata<'a> {
    artist_name: &'a str,
    track_name: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    release_name: Option<&'a str>,
    additional_info: AdditionalInfo<'a>,
}

/// `artist_names`, `skipped` and `starr_source` are not in the
/// documentation's list, which allows further fields.
#[derive(Serialize)]
struct AdditionalInfo<'a> {
    #[serde(skip_serializing_if = "Option::is_none")]
    tracknumber: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    duration_ms: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    duration_played_ms: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    skipped: Option<bool>,
    #[serde(skip_serializing_if = "<[_]>::is_empty")]
    artist_names: &'a [Option<String>],
    #[serde(skip_serializing_if = "<[_]>::is_empty")]
    artist_mbids: &'a [Option<String>],
    #[serde(skip_serializing_if = "Option::is_none")]
    recording_mbid: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    release_mbid: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    release_group_mbid: Option<&'a str>,
    /// The service's domain, for plays at an online service.
    #[serde(skip_serializing_if = "Option::is_none")]
    music_service: Option<&'static str>,
    /// How the play came to Starr.
    starr_source: &'static str,
}

impl<'a> From<&'a StoredPlay> for Listen<'a> {
    fn from(play: &'a StoredPlay) -> Self {
        let song = &play.song;
        let (starr_source, music_service) = match play.source {
            PlaySource::Received => ("received", None),
            PlaySource::Spotify => ("spotify", Some("spotify.com")),
            PlaySource::MusicServer => ("music_server", None),
            PlaySource::Unknown => ("unknown", None),
        };
        Self {
            listened_at: play.played_at.timestamp(),
            track_metadata: TrackMetadata {
                artist_name: &song.artist,
                track_name: &song.title,
                release_name: song.album.as_deref(),
                additional_info: AdditionalInfo {
                    tracknumber: song.track_number,
                    duration_ms: song.duration_ms,
                    duration_played_ms: play.ms_heard,
                    skipped: play.skipped,
                    artist_names: &song.artist_names,
                    artist_mbids: &song.artist_mbids,
                    recording_mbid: song.recording_mbid.as_deref(),
                    release_mbid: song.release_mbid.as_deref(),
                    release_group_mbid: song.release_group_mbid.as_deref(),
                    music_service,
                    starr_source,
                },
            },
        }
    }
}

/// What the writer hands to the connection.
enum Part {
    Bytes(Bytes),
    /// The file is complete.
    End,
}

/// Why an export ended before its end.
#[derive(Debug, thiserror::Error)]
enum BrokenOff {
    #[error(transparent)]
    Db(#[from] DbError),
    #[error("a play could not be written as JSON")]
    Json(#[from] serde_json::Error),
    /// The member deleted their plays, faster than they were sent.
    #[error("plays were deleted meanwhile")]
    Deleted,
    /// Nobody to tell.
    #[error("the client went away")]
    ClientGone,
}

/// Write the member's plays into `parts`.
async fn write(db: &Database, member_id: i64, parts: &mpsc::Sender<Part>) -> Result<(), BrokenOff> {
    let send = async |part| parts.send(part).await.map_err(|_| BrokenOff::ClientGone);
    let mut text = START.as_bytes().to_vec();
    let (mut after, mut first) = (None, true);
    loop {
        let (plays, last) = db.plays_after(member_id, after, PAGE).await?;
        // Plays are deleted oldest first: while the one this page follows is
        // still there, none is missing between them.
        if let Some(previous) = after
            && !db.has_play_at(member_id, previous).await?
        {
            return Err(BrokenOff::Deleted);
        }
        if last.is_none() {
            break;
        }
        for play in &plays {
            text.extend_from_slice(if first { b"\n" } else { b",\n" });
            serde_json::to_writer(&mut text, &Listen::from(play))?;
            first = false;
        }
        after = last;
        send(Part::Bytes(std::mem::take(&mut text).into())).await?;
    }
    text.extend_from_slice(END.as_bytes());
    send(Part::Bytes(text.into())).await?;
    send(Part::End).await
}

/// The members whose export is being sent (one web process).
#[derive(Debug, Default)]
pub(crate) struct RunningExports(Mutex<HashSet<i64>>);

impl RunningExports {
    /// Start `member`'s export, unless one runs already.
    fn start(self: &Arc<Self>, member: i64) -> Result<Running, ApiError> {
        let mut running = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if !running.insert(member) {
            return Err(ApiError::RateLimited {
                code: "plays.export_running",
                retry_after: RETRY_AFTER,
            });
        }
        Ok(Running {
            exports: Arc::clone(self),
            member,
        })
    }
}

/// One member's export, until the file it is sent in is gone: complete,
/// broken off, or given up by the client. A download the browser paused
/// still runs.
struct Running {
    exports: Arc<RunningExports>,
    member: i64,
}

impl Drop for Running {
    fn drop(&mut self) {
        let mut running = self
            .exports
            .0
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        running.remove(&self.member);
    }
}

/// The parts as one stream of bytes. It ends well only after [`Part::End`]:
/// a writer that stops before, for whatever reason, is an error.
struct Export {
    parts: mpsc::Receiver<Part>,
    current: Bytes,
    complete: bool,
    /// Frees the member's slot once the file is gone.
    _running: Running,
}

impl AsyncRead for Export {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        while self.current.is_empty() && !self.complete {
            match ready!(self.parts.poll_recv(cx)) {
                Some(Part::Bytes(bytes)) => self.current = bytes,
                Some(Part::End) => self.complete = true,
                None => return Poll::Ready(Err(io::Error::other("the export broke off"))),
            }
        }
        let taken = self.current.len().min(buf.remaining());
        buf.put_slice(&self.current.split_to(taken));
        Poll::Ready(Ok(()))
    }
}

/// All music plays Starr has of the logged-in member, as one JSON file to
/// keep: a `ListenBrainz` submission (`listen_type` `import`) whose
/// `payload` has one listen per play, oldest first. `additional_info` also
/// says how the play came to Starr (`starr_source`: `received`, `spotify`,
/// `music_server`), how long it was heard (`duration_played_ms`) and whether
/// it was skipped, where known. The file is sent while it is read; if that
/// fails half way, the connection breaks off and the JSON is incomplete
/// (behind a proxy that speaks HTTP/1.0 to Starr only the latter shows).
/// A member has one export at a time; another one starts once the file
/// before is complete or its download was given up.
#[utoipa::path(get, path = "/api/v1/me/plays/export", tag = "me",
    responses(
        (status = 200, description = "The file, as an attachment", body = serde_json::Value,
            content_type = "application/json"),
        (status = 429, description = "`plays.export_running` (an export of this member's plays is still being sent; `Retry-After` in seconds)", body = ErrorBody),
        (status = 401, description = "`auth.unauthenticated`", body = ErrorBody),
        (status = 403, description = "`auth.forbidden` (admin session)", body = ErrorBody),
    ))]
pub async fn export_my_plays(
    MemberSession(session): MemberSession,
    State(state): State<AppState>,
) -> Result<Response, ApiError> {
    let member = session.subject.id;
    let running = state.play_exports.start(member)?;
    let (sender, parts) = mpsc::channel(1);
    let db = state.db.clone();
    tokio::spawn(async move {
        match write(&db, member, &sender).await {
            Ok(()) | Err(BrokenOff::ClientGone) => {}
            Err(err) => tracing::warn!(error = %err, "an export of plays broke off"),
        }
    });
    let file = Export {
        parts,
        current: Bytes::new(),
        complete: false,
        _running: running,
    };
    let name = state.clock.now().format("starr-plays-%Y-%m-%d.json");
    Ok((
        [
            (header::CONTENT_TYPE, "application/json".to_owned()),
            (
                header::CONTENT_DISPOSITION,
                format!("attachment; filename=\"{name}\""),
            ),
        ],
        Body::from_stream(ReaderStream::with_capacity(file, CHUNK)),
    )
        .into_response())
}
