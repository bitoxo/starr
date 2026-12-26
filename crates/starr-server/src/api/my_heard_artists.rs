//! From a member's listening history to follows:
//! `/api/v1/me/plays/artists` lists the artists they play most,
//! `…/matching` has the job `artists.match` find out which `MusicBrainz`
//! artist each of them is, `…/match` takes the member's word where that is
//! not certain, and `…/follows` follows those they ticked.
//!
//! Guarded like [`super::my_plays`]: only for the member, or an admin in the
//! view of the member they are linked to. The artists on offer for an
//! uncertain name are read from the cached search answer; reading the list
//! asks nobody outside Starr.

use std::collections::{BTreeMap, BTreeSet};

use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use starr_core::heard_artists::{
    ArtistHit, HeardArtist, Judgement, MAX_CANDIDATES, SentId, Settled, judge, settled,
};
use starr_core::listening::reading;
use starr_db::invitations::PresetArtist;
use starr_worker::catalog::CatalogOpenError;
use utoipa::ToSchema;
use uuid::Uuid;

use super::error::{ApiError, ErrorBody};
use super::follows;
use crate::AppState;
use crate::auth::MemberSession;

/// Whether Starr is finding out who the artists are.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum HeardArtistsMatching {
    /// Not asked for, or done.
    Idle,
    /// In progress: more artists are matched every few seconds.
    Running,
    /// Goes on by itself in some minutes: the catalog does not answer.
    Paused,
}

/// Which catalog artist a name in the plays stands for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum HeardArtistState {
    /// Not searched for yet, or refused by the catalog. A search is
    /// remembered for a day at most: what was `choose` or `notFound` is open
    /// again afterwards, until matching is started once more.
    Open,
    /// It is `mbid`: can be followed.
    Matched,
    /// The member has to pick one of `candidates`, or none.
    Choose,
    /// The search found nobody.
    NotFound,
    /// None of the candidates, said the member. They can still pick one.
    Dismissed,
}

/// An artist a name may stand for.
#[derive(Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ArtistCandidate {
    mbid: String,
    name: String,
    /// A few words that tell artists of one name apart.
    disambiguation: Option<String>,
    /// ISO 3166-1 code, such as `AT`.
    country: Option<String>,
    /// As the catalog says it: `Person`, `Group`, `Orchestra`, `Choir`, …
    #[serde(rename = "type")]
    kind: Option<String>,
}

/// An artist the member plays often.
#[derive(Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct MyHeardArtist {
    name: String,
    /// Time heard, counted as in `MyListeningSummary`; songs with a guest
    /// ("A feat. B") count for the artist before the "feat.".
    ms_heard: u64,
    plays: u64,
    last_played_at: DateTime<Utc>,
    state: HeardArtistState,
    /// The artist's `MusicBrainz` ID, only when `matched`. Two names can be
    /// the same artist.
    mbid: Option<String>,
    /// The member follows the matched artist.
    following: bool,
    /// Whom to pick from, the likeliest first: when `choose`, and when
    /// `dismissed` as long as the search is remembered (a day).
    candidates: Vec<ArtistCandidate>,
}

/// The artists a member plays most.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct MyHeardArtists {
    matching: HeardArtistsMatching,
    /// Artists with at least five hours in all, or one in the last 15
    /// months: at most 200, the longest heard first.
    artists: Vec<MyHeardArtist>,
}

/// What a member says about a name in their plays.
#[derive(Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PickHeardArtist {
    /// The `name` of the listed artist.
    name: String,
    /// The `mbid` of one of its candidates; `null`: none of these. Always
    /// sent: leaving it out is no answer.
    #[schema(required)]
    #[serde(deserialize_with = "Option::deserialize")]
    mbid: Option<String>,
}

/// The artists a member ticked.
#[derive(Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FollowHeardArtists {
    /// The `mbid` of listed artists that are `matched`.
    mbids: Vec<String>,
}

#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct HeardArtistsFollowed {
    /// How many are followed since now.
    created: usize,
    /// How many of them the member followed already.
    already_following: usize,
}

/// `Debug` without the names: what a member listens to stays out of logs.
macro_rules! nameless_debug {
    ($($type:ident),+) => {$(
        impl std::fmt::Debug for $type {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str(concat!(stringify!($type), "(..)"))
            }
        }
    )+};
}
nameless_debug!(
    ArtistCandidate,
    MyHeardArtist,
    PickHeardArtist,
    FollowHeardArtists
);

/// Where a name stands.
enum Standing {
    Open,
    Matched(Uuid),
    Choose(Vec<ArtistHit>),
    NotFound,
    Dismissed(Vec<ArtistHit>),
}

/// The artists a member plays most and where each stands.
async fn standings(
    state: &AppState,
    member_id: i64,
) -> Result<Vec<(HeardArtist, Standing)>, ApiError> {
    let now = state.clock.now();
    let artists = state.db.often_heard_artists(member_id, now).await?;
    let known = state.db.known_artists(member_id).await?;
    let catalog = match state.catalog.musicbrainz_lookups(&state.db).await {
        Ok(service) => Some(service.catalog),
        Err(CatalogOpenError::Db(err)) => return Err(err.into()),
        // Without the catalog what is matched can still be shown.
        Err(_) => None,
    };
    let mut standings = Vec::with_capacity(artists.len());
    for artist in artists {
        let known = known.get(&artist.key).copied().unwrap_or_default();
        let settled = settled(artist.sent, known.matched);
        let standing = if let Settled::Matched(mbid) = settled {
            Standing::Matched(mbid)
        } else {
            let hits = match &catalog {
                Some(catalog) if known.asked_lately(now) => {
                    catalog.cached_artists_named(&artist.key).await
                }
                _ => None,
            };
            if settled == Settled::Dismissed {
                Standing::Dismissed(on_offer(&artist, hits.unwrap_or_default()))
            } else {
                match hits.map(|hits| judge(&artist, hits)) {
                    Some(Judgement::Unclear(hits)) => Standing::Choose(hits),
                    Some(Judgement::NotFound) => Standing::NotFound,
                    // Not stored yet: the job is about to.
                    Some(Judgement::Match(_)) | None => Standing::Open,
                }
            }
        };
        standings.push((artist, standing));
    }
    Ok(standings)
}

/// Whom a member can still pick for a name they dismissed: what the search
/// found, and the artist the plays name.
fn on_offer(artist: &HeardArtist, hits: Vec<ArtistHit>) -> Vec<ArtistHit> {
    let mut offered = match judge(artist, hits.clone()) {
        Judgement::Match(mbid) => hits.into_iter().filter(|hit| hit.mbid == mbid).collect(),
        Judgement::Unclear(hits) => hits,
        Judgement::NotFound => Vec::new(),
    };
    if let SentId::One(mbid) = artist.sent
        && !offered.iter().any(|hit| hit.mbid == mbid)
    {
        offered.insert(
            0,
            ArtistHit {
                mbid,
                name: artist.name.clone(),
                score: 0,
                disambiguation: None,
                country: None,
                kind: None,
            },
        );
        offered.truncate(MAX_CANDIDATES);
    }
    offered
}

pub(super) fn candidates(hits: Vec<ArtistHit>) -> Vec<ArtistCandidate> {
    hits.into_iter()
        .map(|hit| ArtistCandidate {
            mbid: hit.mbid.hyphenated().to_string(),
            name: hit.name,
            disambiguation: hit.disambiguation,
            country: hit.country,
            kind: hit.kind,
        })
        .collect()
}

/// The artists the logged-in member plays most, which catalog artist each of
/// them is as far as Starr knows, and whether they follow them. Asks nobody
/// outside Starr: `POST /api/v1/me/plays/artists/matching` starts that.
#[utoipa::path(get, path = "/api/v1/me/plays/artists", tag = "me",
    responses(
        (status = 200, body = MyHeardArtists),
        (status = 401, description = "`auth.unauthenticated`", body = ErrorBody),
        (status = 403, description = "`auth.forbidden` (admin session)", body = ErrorBody),
    ))]
pub async fn list_heard_artists(
    MemberSession(session): MemberSession,
    State(state): State<AppState>,
) -> Result<Json<MyHeardArtists>, ApiError> {
    let member_id = session.subject.id;
    // First: matching that ends while the list is read left nothing out.
    let matching = match state.db.artist_match_request(member_id).await? {
        None => HeardArtistsMatching::Idle,
        Some(request) if request.run_after > state.clock.now() => HeardArtistsMatching::Paused,
        Some(_) => HeardArtistsMatching::Running,
    };
    let follows = state.db.member_follows(member_id).await?;
    let followed: BTreeSet<Uuid> = follows.iter().filter_map(|f| f.mb_artist).collect();
    let artists = standings(&state, member_id)
        .await?
        .into_iter()
        .filter_map(|(artist, standing)| {
            let (state, mbid, hits) = match standing {
                Standing::Open => (HeardArtistState::Open, None, Vec::new()),
                Standing::Matched(mbid) => (HeardArtistState::Matched, Some(mbid), Vec::new()),
                Standing::Choose(hits) => (HeardArtistState::Choose, None, hits),
                Standing::NotFound => (HeardArtistState::NotFound, None, Vec::new()),
                Standing::Dismissed(hits) => (HeardArtistState::Dismissed, None, hits),
            };
            Some(MyHeardArtist {
                last_played_at: DateTime::from_timestamp(artist.last_played_at, 0)?,
                name: artist.name,
                ms_heard: artist.heard.milliseconds,
                plays: artist.heard.plays,
                state,
                mbid: mbid.map(|id| id.hyphenated().to_string()),
                following: mbid.is_some_and(|id| followed.contains(&id)),
                candidates: candidates(hits),
            })
        })
        .collect();
    Ok(Json(MyHeardArtists { matching, artists }))
}

/// Find out which catalog artists the logged-in member plays most: in the
/// background, the most played first, with every result in
/// `GET /api/v1/me/plays/artists` at once. Only names are searched for that
/// are still open. Doing it again while it runs changes nothing.
#[utoipa::path(post, path = "/api/v1/me/plays/artists/matching", tag = "me",
    responses(
        (status = 202, description = "Matching runs, or there is nothing to match"),
        (status = 409, body = ErrorBody, description = "`requests.category_not_ready`"),
        (status = 422, body = ErrorBody, description = "`requests.not_entitled`"),
        (status = 401, description = "`auth.unauthenticated`", body = ErrorBody),
        (status = 403, description = "`auth.forbidden` (admin session)", body = ErrorBody),
    ))]
pub async fn match_heard_artists(
    MemberSession(session): MemberSession,
    State(state): State<AppState>,
) -> Result<StatusCode, ApiError> {
    let member_id = session.subject.id;
    follows::may_follow_artists(&state, member_id).await?;
    state
        .db
        .request_artist_matching(member_id, state.clock.now())
        .await?;
    starr_worker::heard_artists::enqueue(&state.db).await?;
    state.wake.notify_one();
    Ok(StatusCode::ACCEPTED)
}

/// Say which artist a name in the logged-in member's plays stands for: one of
/// its candidates, or none of them. That holds until they say otherwise or
/// delete their plays.
#[utoipa::path(put, path = "/api/v1/me/plays/artists/match", tag = "me",
    request_body = PickHeardArtist,
    responses(
        (status = 204, description = "Noted"),
        (status = 404, body = ErrorBody, description = "`plays.artist_not_listed`: not among the artists played most"),
        (status = 409, body = ErrorBody, description = "`plays.artist_not_offered`: not one of the candidates, or those are no longer remembered (read the list again)"),
        (status = 401, description = "`auth.unauthenticated`", body = ErrorBody),
        (status = 403, description = "`auth.forbidden` (admin session)", body = ErrorBody),
    ))]
pub async fn pick_heard_artist(
    MemberSession(session): MemberSession,
    State(state): State<AppState>,
    Json(body): Json<PickHeardArtist>,
) -> Result<StatusCode, ApiError> {
    let member_id = session.subject.id;
    let key = reading(&body.name);
    let (_, standing) = standings(&state, member_id)
        .await?
        .into_iter()
        .find(|(artist, _)| artist.key == key)
        .ok_or(ApiError::NotFound("plays.artist_not_listed"))?;
    let not_offered = ApiError::Conflict("plays.artist_not_offered");
    let picked = match &body.mbid {
        None => None,
        Some(mbid) => match Uuid::parse_str(mbid) {
            Ok(mbid) => Some(mbid),
            Err(_) => return Err(not_offered),
        },
    };
    if let Some(mbid) = picked {
        let offered = match standing {
            Standing::Matched(matched) => matched == mbid,
            Standing::Choose(hits) | Standing::Dismissed(hits) => {
                hits.iter().any(|hit| hit.mbid == mbid)
            }
            Standing::Open | Standing::NotFound => false,
        };
        if !offered {
            return Err(not_offered);
        }
    }
    if !state.db.pick_artist(member_id, &key, picked).await? {
        return Err(ApiError::NotFound("plays.artist_not_listed"));
    }
    Ok(StatusCode::NO_CONTENT)
}

/// Follow several of the artists the logged-in member plays most, each as
/// `POST /api/v1/follows` does: what they released in the last 30 days is
/// asked for too. Only artists matched in the member's own list; those
/// followed already stay as they are, so repeating it is safe.
#[utoipa::path(post, path = "/api/v1/me/plays/artists/follows", tag = "me",
    request_body = FollowHeardArtists,
    responses(
        (status = 200, body = HeardArtistsFollowed),
        (status = 409, body = ErrorBody, description = "`requests.category_not_ready`"),
        (status = 422, body = ErrorBody, description = "`requests.not_entitled`; `plays.artist_not_matched`: one of them is not a matched artist of the list, and none is followed"),
        (status = 401, description = "`auth.unauthenticated`", body = ErrorBody),
        (status = 403, description = "`auth.forbidden` (admin session)", body = ErrorBody),
    ))]
pub async fn follow_heard_artists(
    MemberSession(session): MemberSession,
    State(state): State<AppState>,
    Json(body): Json<FollowHeardArtists>,
) -> Result<Json<HeardArtistsFollowed>, ApiError> {
    let member_id = session.subject.id;
    follows::may_follow_artists(&state, member_id).await?;
    let mut matched: BTreeMap<Uuid, String> = BTreeMap::new();
    for (artist, standing) in standings(&state, member_id).await? {
        if let Standing::Matched(mbid) = standing {
            // The most played of two names for one artist.
            matched.entry(mbid).or_insert(artist.name);
        }
    }
    let not_matched = || ApiError::Validation("plays.artist_not_matched");
    let ticked = body
        .mbids
        .iter()
        .map(|mbid| Uuid::parse_str(mbid).map_err(|_| not_matched()))
        .collect::<Result<BTreeSet<Uuid>, ApiError>>()?;
    let artists = ticked
        .into_iter()
        .map(|mbid| {
            let name = matched.remove(&mbid).ok_or_else(not_matched)?;
            Ok(PresetArtist {
                mbid: mbid.hyphenated().to_string(),
                name: follows::printable_name(&name),
            })
        })
        .collect::<Result<Vec<_>, ApiError>>()?;
    let total = artists.len();
    // A task of its own: leaving the page must not stop it half way.
    let created =
        tokio::spawn(
            async move { follows::follow_heard_artists(&state, &session, &artists).await },
        )
        .await??;
    Ok(Json(HeardArtistsFollowed {
        created,
        already_following: total - created,
    }))
}
