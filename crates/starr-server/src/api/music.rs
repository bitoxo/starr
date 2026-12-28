//! Artists, albums and labels for members: the artist, album and label
//! views with each album's status, and album requests. Labels are followed,
//! never requested.
//!
//! Details come from the music category's default catalog (`MusicBrainz`)
//! in the web process; while it is overloaded or unreachable, Deezer's
//! data stands in, read live, for an album or artist mapped to Deezer. Covers are release-group MBIDs for
//! `/api/v1/images/caa/{size}/{ref}`; an artist shows Deezer's picture
//! where Deezer is on and maps them, else the newest album's cover
//! (`artist_pictures`).
//!
//! A music request is the artist's, with one item per album (release
//! group): albums are stored under their artist when they are requested,
//! and only then (an artist's discography is a catalog read, not data
//! Starr keeps). Availability: where the music category has consume
//! services (Navidrome, the music libraries of Jellyfin/Emby), an album is
//! there when one of them lists its release group, matched by MBID only;
//! without any, when Lidarr has a file for every track of the release it
//! monitors (`TitlePresence::NoService`).

use std::collections::{BTreeMap, BTreeSet};

use axum::Json;
use axum::extract::{Path, Query, State};
use chrono::{Datelike, NaiveDate};
use serde::{Deserialize, Serialize};
use serde_json::json;
use starr_adapter_musicbrainz::MusicBrainz;
use starr_core::adapters::AdapterError;
use starr_core::catalog::{
    Catalog, CatalogDetails, CatalogEntry, CatalogRef, Child, ExternalId, MediaKind, Relevance,
    label_albums,
};
use starr_core::members::{Category, RequestMode};
use starr_core::requests::{self as rules, Availability, ConsumePresence};
use starr_db::catalog::{CatalogItem, Provenance};
use starr_db::categories::ServiceRole;
use starr_db::deezer::DeezerKind;
use starr_db::requests::{NewRequest, RequestFollow, TitlePresence, Unit, UnitFacts};
use starr_worker::catalog::{AnyCatalog, Discography, DiscographyRead};
use utoipa::{IntoParams, ToSchema};
use uuid::Uuid;

use super::artist_pictures::ArtistPictures;
use super::catalog::{
    ReleaseTypeDto, SecondaryTypeDto, adapter_error, file_name, open_catalog, open_error,
};
use super::common::{CategoryDto, OpenInLink, OwnUserIds, audit_session, open_in_links};
use super::discover::{BrowsableCatalog, browsable, release_entry};
use super::error::{ApiError, ErrorBody};
use super::follows::{artist_cutoff, enqueue_check, follow_known_artist, keep_recent_albums};
use super::journey::{MemberRequests, UnitJourney};
use super::notifications;
use super::requests::{
    AvailabilityDto, CreateRequest, CreatedRequest, MemberTitleStatus, SkipReason, availability,
    enqueue_submit, member_title_status, my_request, natural_key, ready_source, source_target,
    split_known, title_ref, title_ref_or_404, unit_stage,
};
use super::title_facts::{Attribution, TrackDto, TracklistReleaseDto};
use crate::AppState;
use crate::auth::{MemberSession, Session};
use starr_worker::deezer_mapping::{Match, Resolver, swap_in_mbids};

/// Language for catalog calls (`MusicBrainz` ignores it).
const LANGUAGE: &str = "en-US";
/// How long a recorded artist or album is kept before it counts as stale.
const METADATA_TTL: chrono::TimeDelta = chrono::TimeDelta::days(30);
/// Most albums one request takes (a discography loads at most 300).
const MAX_ALBUMS: usize = 300;
/// Most albums one request reads in full for their track count (about
/// two `MusicBrainz` lookups each at its pace); the others count as
/// partly there.
const MAX_TRACK_COUNTS: usize = 10;

/// Whether `MusicBrainz` knows a Deezer album or artist.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum MusicBrainzMatchDto {
    /// It is the release group (artist) in `musicbrainzId`: open that.
    Found,
    /// Not (yet): Lidarr cannot fetch it. Starr asks again later.
    NotFound,
    /// `MusicBrainz` could not be asked right now.
    Unknown,
}

impl MusicBrainzMatchDto {
    fn of(found: Match) -> (Option<Self>, Option<String>) {
        match found {
            Match::Found(mbid) => (Some(Self::Found), Some(mbid.hyphenated().to_string())),
            Match::NotFound => (Some(Self::NotFound), None),
            Match::Unknown => (Some(Self::Unknown), None),
        }
    }
}

/// Why an album or artist page shows other data than `MusicBrainz`'s
/// under its MBID: Deezer's (albums and artists), or what Starr stored
/// (artists only).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum FallbackDto {
    /// `MusicBrainz` could not be reached: Deezer's data, read live for
    /// a title mapped to it, stands in.
    MusicbrainzUnreachable,
    /// Deezer is music's priority 1: a title mapped to Deezer shows
    /// Deezer's data, read live.
    DeezerFirst,
    /// `MusicBrainz` could not be reached and no Deezer stands in: what
    /// Starr stored of the artist (their name and picture, the recent
    /// albums it keeps of a followed artist). Enough to follow them;
    /// albums are not requested from it.
    Stored,
}

/// An album in an artist's discography.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct DiscographyAlbum {
    /// Release-group MBID.
    id: String,
    title: String,
    year: Option<i32>,
    /// First release; partial dates count as their first day.
    release_date: Option<NaiveDate>,
    release_type: Option<ReleaseTypeDto>,
    secondary_types: Vec<SecondaryTypeDto>,
    /// Release-group MBID for `/api/v1/images/caa/{size}/{ref}`.
    cover: Option<String>,
    /// Shown without "Show all": the category's release types (album and
    /// EP without secondary types by default). Without `all` every album
    /// is, except for an artist with none (then the whole discography
    /// comes, every album outside the default view).
    in_default_view: bool,
    /// How often it was played (`ListenBrainz` listens, CC0); `null` when
    /// unknown or `ListenBrainz` did not answer in time.
    listens: Option<u64>,
    status: AvailabilityDto,
    /// The member has an open request for it.
    requested_by_me: bool,
}

/// An artist with their discography.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ArtistDetails {
    /// Artist MBID.
    id: String,
    category: CategoryDto,
    name: String,
    /// `MusicBrainz`'s note telling same-named artists apart.
    disambiguation: String,
    /// The artist's picture, one rule wherever an artist is shown:
    /// Deezer's (`deezer:<ref>`, read live by the image proxy, never
    /// stored) while Deezer is a music catalog and the artist is mapped to
    /// it, else the newest released album's cover (`MusicBrainz` has no
    /// artist pictures), else `null`.
    cover: Option<String>,
    /// Newest first, undated last. Without `all` the default view (up to
    /// 300), or the whole discography for an artist with nothing in it.
    albums: Vec<DiscographyAlbum>,
    /// Requests can be made in the category right now (the music source is
    /// set up completely).
    requestable: bool,
    /// The journeys of the member's open album requests of this artist,
    /// one per album (`album` set).
    journeys: Vec<UnitJourney>,
    /// `MusicBrainz` genre names, most voted first.
    genres: Vec<String>,
    /// Credits for what is shown (`MusicBrainz` genres, CC BY-NC-SA).
    attributions: Vec<Attribution>,
    /// Deezer's view (`deezer:` id) only: whether `MusicBrainz` knows the
    /// artist; `null` on `MusicBrainz` pages.
    musicbrainz_match: Option<MusicBrainzMatchDto>,
    /// Deezer's view only: the artist MBID it is, whose page to open instead.
    musicbrainz_id: Option<String>,
    /// Set when this page of an artist MBID shows Deezer's data, read
    /// live: their Deezer albums, the mapped ones under their MBID, no
    /// genres, no listens. `stored`: what Starr stored of the artist
    /// while `MusicBrainz` cannot be reached (only the recent albums kept
    /// for follows, no count of the whole discography); follow, but no
    /// album requests from it. `null` for `MusicBrainz`'s own data.
    fallback: Option<FallbackDto>,
    /// Whether "Show all" can list albums beyond those `inDefaultView`:
    /// `false` for Deezer's albums (`fallback` set, or Deezer's view) and
    /// where music runs on Deezer alone (the page has every album it can
    /// get and shows those the relevance admits).
    show_all: bool,
}

/// An album.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AlbumDetails {
    /// Release-group MBID.
    id: String,
    category: CategoryDto,
    title: String,
    /// The artist credit as printed (e.g. `A & B`).
    artist: String,
    /// The first credited artist's MBID, for the artist view.
    artist_id: Option<String>,
    year: Option<i32>,
    release_date: Option<NaiveDate>,
    release_type: Option<ReleaseTypeDto>,
    secondary_types: Vec<SecondaryTypeDto>,
    /// Tracks of the release the album is counted by.
    track_count: Option<u32>,
    disambiguation: String,
    cover: Option<String>,
    status: AvailabilityDto,
    /// The member has an open request for it.
    requested_by_me: bool,
    /// Requests can be made in the category right now (the music source is
    /// set up completely and the album names its artist).
    requestable: bool,
    /// The journey of the member's open request for it; empty without one.
    journeys: Vec<UnitJourney>,
    /// Available (or partly): where to listen to it (Navidrome, the music
    /// libraries of Jellyfin/Emby with a public URL).
    open_in: Vec<OpenInLink>,
    /// The tracklist of the release the track count is of.
    tracks: Vec<TrackDto>,
    /// Which release that is.
    tracklist_release: Option<TracklistReleaseDto>,
    /// The release's first label.
    label: Option<String>,
    /// That label's MBID, for the label view (`/api/v1/labels/{id}`).
    label_id: Option<String>,
    /// `MusicBrainz` genre names, most voted first.
    genres: Vec<String>,
    /// Credits for what is shown (`MusicBrainz` genres, CC BY-NC-SA).
    attributions: Vec<Attribution>,
    /// Deezer's view (`deezer:` id) only: whether `MusicBrainz` knows the
    /// album; `null` on `MusicBrainz` pages. Only an album `MusicBrainz`
    /// knows can be requested (Lidarr fetches by release group).
    musicbrainz_match: Option<MusicBrainzMatchDto>,
    /// Deezer's view only: the release-group MBID it is, whose page to
    /// open instead.
    musicbrainz_id: Option<String>,
    /// Set when this page of a release-group MBID shows Deezer's data,
    /// read live (no label page, no `MusicBrainz` genres); the request
    /// still goes by the MBID. Never `stored`. `null` for `MusicBrainz`'s
    /// own data.
    fallback: Option<FallbackDto>,
}

/// Artist `title` with `discography`, as the web reads it: a stored copy
/// at once, however old, refreshed in the background once it is a day old.
async fn read_artist(
    catalog: &AnyCatalog,
    title: &CatalogRef,
    discography: Discography<'_>,
) -> Result<CatalogDetails, AdapterError> {
    catalog
        .artist(title, discography, DiscographyRead::ServeStale, LANGUAGE)
        .await
}

/// Artist `title` with its default view under `relevance`. An artist with
/// no album of the relevance's types (only singles or compilations, say)
/// would show an empty page: then the whole discography, so the member
/// sees what there is ("Show all" then reads the same cache entries).
async fn default_view(
    catalog: &AnyCatalog,
    title: &CatalogRef,
    relevance: &Relevance,
) -> Result<CatalogDetails, AdapterError> {
    let details = read_artist(catalog, title, Discography::Relevant(relevance)).await?;
    if details.albums().next().is_some() {
        return Ok(details);
    }
    read_artist(catalog, title, Discography::All).await
}

/// The music relevance of catalog `role`: album and EP without secondary
/// types until an admin saves one, and if the saved one cannot be read
/// (as `follows.check` does, which logs and goes on).
pub(crate) fn music_relevance(role: &ServiceRole) -> Relevance {
    match role.relevance() {
        Ok(relevance) => relevance.unwrap_or_else(Relevance::music_default),
        Err(err) => {
            tracing::error!(error = %err, "the music relevance cannot be read");
            Relevance::music_default()
        }
    }
}

fn discography_album(
    entry: CatalogEntry,
    relevance: &Relevance,
    known: &BTreeMap<String, (Availability, bool)>,
) -> DiscographyAlbum {
    let album = entry.album;
    let (release_type, secondary_types, listens) =
        album.map_or_default(|a| (a.primary_type, a.secondary_types, a.listens));
    let (status, mine) = known
        .get(&entry.item.id)
        .copied()
        .unwrap_or((Availability::New, false));
    DiscographyAlbum {
        in_default_view: relevance.admits_album(release_type, &secondary_types),
        id: entry.item.id,
        title: entry.title,
        year: entry.release_date.map(|d| d.year()),
        release_date: entry.release_date,
        release_type: release_type.map(Into::into),
        secondary_types: secondary_types.into_iter().map(Into::into).collect(),
        cover: file_name(entry.poster),
        listens,
        status: status.into(),
        requested_by_me: mine,
    }
}

/// The cover of the newest album of `albums` released by `now`, as
/// `MusicBrainz`'s artist has it (Deezer's artists have none): the
/// picture of an artist without one of their own.
fn newest_cover(albums: &[DiscographyAlbum], now: chrono::DateTime<chrono::Utc>) -> Option<String> {
    let today = now.date_naive();
    albums
        .iter()
        .filter(|a| a.in_default_view && a.release_date.is_some_and(|d| d <= today))
        .filter_map(|a| Some((a.release_date, a.cover.as_ref()?)))
        .max_by_key(|(date, _)| *date)
        .map(|(_, cover)| cover_poster(cover))
}

/// A cover as the API names it (an MBID for the Cover Art Archive, or
/// `deezer:<ref>`) back in the `<source>:<ref>` convention.
fn cover_poster(cover: &str) -> String {
    if cover.starts_with(starr_adapter_deezer::images::POSTER_PREFIX) {
        cover.to_owned()
    } else {
        format!("caa:{cover}")
    }
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
#[serde(rename_all = "camelCase")]
pub struct ArtistQuery {
    /// "Show all": the whole discography (up to 300 release groups) instead
    /// of the default view.
    #[serde(default)]
    all: bool,
}

/// An artist and their discography, grouped by the client. By default only
/// the albums of the category's release types (the default view, one
/// `MusicBrainz` search); `all=true` loads the whole discography for "Show
/// all", albums outside the release types marked. Each album has the
/// member's status (available, requested by anyone, new) and its
/// `ListenBrainz` listens, read in parallel and left out (`null`) when
/// `ListenBrainz` fails or does not answer within two seconds.
#[utoipa::path(get, path = "/api/v1/artists/{id}", tag = "discover",
    params(("id" = String, Path, description = "Artist MBID (lower case), as in `TitleCard.id`; or `deezer:<id>` for Deezer's read-only view (music with Deezer as a catalog only)"), ArtistQuery),
    responses(
        (status = 200, body = ArtistDetails),
        (status = 404, body = ErrorBody, description = "`discover.unavailable` (not entitled to music, or switched off), `catalog.not_found` (also: Deezer is the only music catalog, so there are no labels)"),
        (status = 409, body = ErrorBody, description = "`discover.not_ready` (switched on, but Discover is not ready there)"),
        (status = 503, body = ErrorBody, description = "`catalog.unavailable` (also while MusicBrainz asks Starr to slow down), unless Deezer stands in for an MBID mapped to it or Starr has stored the artist (200 with `fallback`)"),
        (status = 401, description = "`auth.unauthenticated`", body = ErrorBody),
        (status = 403, description = "`auth.forbidden` (admin session)", body = ErrorBody),
        (status = 500, body = ErrorBody),
    ))]
pub async fn artist_details(
    MemberSession(session): MemberSession,
    State(state): State<AppState>,
    Path(id): Path<String>,
    Query(query): Query<ArtistQuery>,
) -> Result<Json<ArtistDetails>, ApiError> {
    let member_id = session.subject.id;
    if let Some(deezer_id) = starr_adapter_deezer::parse_id(&id) {
        return deezer_artist(&state, member_id, deezer_id).await.map(Json);
    }
    let title = title_ref_or_404(MediaKind::Artist, &id)?;
    let catalog = browsable(&state, member_id, Category::Music).await?;
    let (details, fallback) =
        read_artist_page(&state, member_id, &catalog, &title, query.all).await?;
    let mut known: BTreeMap<String, (Availability, bool)> =
        member_title_status(&state, member_id, &title)
            .await?
            .seasons
            .into_iter()
            .filter_map(|u| Some((u.album?.hyphenated().to_string(), (u.status, u.mine))))
            .collect();
    // Albums nobody requested count as available where a music library
    // has them (by release group).
    let discography: Vec<uuid::Uuid> = details
        .children
        .iter()
        .filter_map(|child| match child {
            Child::Album(album) => uuid::Uuid::parse_str(&album.item.id).ok(),
            Child::Season(_) | Child::Scene(_) => None,
        })
        .collect();
    if let TitlePresence::Albums(present) = state
        .db
        .album_presence(Category::Music, &discography)
        .await?
    {
        for (rg, tracks) in present {
            let id = rg.hyphenated().to_string();
            let count = details
                .albums()
                .find(|a| a.item.id == id)
                .and_then(|a| a.album.as_ref().and_then(|f| f.track_count));
            let status = rules::unit_availability(
                None,
                false,
                ConsumePresence::Present { episodes: tracks },
                Some(rules::album_tracks(count)),
            );
            if status != Availability::New {
                known.entry(id).or_insert((status, false));
            }
        }
    }
    let mut albums: Vec<DiscographyAlbum> = details
        .children
        .into_iter()
        .filter_map(|child| match child {
            Child::Album(album) => Some(discography_album(*album, &catalog.relevance, &known)),
            Child::Season(_) | Child::Scene(_) => None,
        })
        .collect();
    // Stored albums are what follows ask for, all there is to show
    // (no "Show all" behind them).
    if fallback == Some(FallbackDto::Stored) {
        for album in &mut albums {
            album.in_default_view = true;
        }
    }
    let journeys = MemberRequests::load(&state, member_id, None)
        .await?
        .title(super::catalog::MediaKindDto::Artist, &title.id);
    let entry = details.entry;
    // One picture rule: Deezer's where mapped, else the newest album's
    // cover (Deezer's own albums where its page stands in).
    let pictures = ArtistPictures::load(
        &state,
        &Uuid::parse_str(&title.id).into_iter().collect::<Vec<_>>(),
    )
    .await?;
    let picture = pictures.picture(
        &title.id,
        entry
            .poster
            .or_else(|| newest_cover(&albums, state.clock.now())),
    );
    let genres: Vec<String> = details.genres.into_iter().map(|g| g.name).collect();
    // Members are not told whose data a page shows (the admin's About
    // page names Deezer); only MusicBrainz's genres carry their licence.
    let attributions = if fallback.is_some() || genres.is_empty() {
        Vec::new()
    } else {
        vec![Attribution::musicbrainz_genres()]
    };
    Ok(Json(ArtistDetails {
        fallback,
        // Deezer's albums are all there is; Deezer alone has no full
        // discography to show (lookups only).
        show_all: fallback.is_none() && !catalog.deezer_alone(),
        genres,
        attributions,
        id: title.id,
        category: Category::Music.into(),
        name: entry.title,
        disambiguation: entry.overview,
        cover: file_name(picture),
        albums,
        requestable: source_target(&state, Category::Music).await?.is_some(),
        journeys,
        musicbrainz_match: None,
        musicbrainz_id: None,
    }))
}

/// The artist page's artist with their albums, by music's priority.
/// `MusicBrainz` first: its default view (or all for `all`), Deezer's
/// artist standing in for a mapped one while `MusicBrainz` fails. Deezer
/// first: Deezer's artist for a mapped one, `MusicBrainz` (as before)
/// when it fails or for one not mapped. Deezer alone: Deezer's for a
/// mapped artist, else `MusicBrainz`'s whole discography by browse
/// (lookups only), without genres; no fallback either way.
async fn read_artist_page(
    state: &AppState,
    member_id: i64,
    catalog: &BrowsableCatalog,
    title: &CatalogRef,
    all: bool,
) -> Result<(CatalogDetails, Option<FallbackDto>), ApiError> {
    if catalog.deezer_first {
        let records = music_records(state).await?;
        if let Some((deezer, id)) = mapped_deezer(state, DeezerKind::Artist, title).await? {
            match deezer_artist_page(state, &records.catalog, &deezer, id).await? {
                Ok(details) => return Ok((details, Some(FallbackDto::DeezerFirst))),
                Err(err) if catalog.deezer_alone() => return Err(adapter_error(&err)),
                Err(err) => {
                    tracing::warn!(error = %err, "Deezer's artist failed; MusicBrainz answers");
                }
            }
        }
        if catalog.deezer_alone() {
            let mut details = match read_artist(&records.catalog, title, Discography::All).await {
                Ok(details) => details,
                Err(err) => {
                    forget_if_deleted(state, DeezerKind::Artist, title, &err).await;
                    return stored_stand_in(state, member_id, title, &err, adapter_error(&err))
                        .await;
                }
            };
            follow_merge(state, DeezerKind::Artist, title, &details.entry.item.id).await;
            details.genres.clear();
            return Ok((details, None));
        }
    }
    let reader = open_catalog(state, catalog.instance_id).await?;
    let listens = reader.artist_listens(title);
    let read = if all {
        read_artist(&reader, title, Discography::All).await
    } else {
        default_view(&reader, title, &catalog.relevance).await
    };
    match read {
        Ok(mut details) => {
            follow_merge(state, DeezerKind::Artist, title, &details.entry.item.id).await;
            listens.add_to(&mut details).await;
            Ok((details, None))
        }
        Err(err) => {
            forget_if_deleted(state, DeezerKind::Artist, title, &err).await;
            // Deezer first was asked already.
            let deezer = if catalog.deezer_first {
                Err(adapter_error(&err))
            } else {
                deezer_artist_for(state, &reader, title, &err).await
            };
            match deezer {
                Ok(details) => Ok((details, Some(FallbackDto::MusicbrainzUnreachable))),
                Err(failed) => stored_stand_in(state, member_id, title, &err, failed).await,
            }
        }
    }
}

/// The artist page from what Starr stored of artist `title`
/// ([`stored_artist`]) for member `member_id`, after `MusicBrainz` failed
/// with `err` in a way that may be stood in for and no Deezer did;
/// otherwise, or when nothing is stored, `failed` as the page's answer.
/// Best effort: a database error reading the stored artist is logged and
/// `failed` answers.
async fn stored_stand_in(
    state: &AppState,
    member_id: i64,
    title: &CatalogRef,
    err: &AdapterError,
    failed: ApiError,
) -> Result<(CatalogDetails, Option<FallbackDto>), ApiError> {
    if !musicbrainz_down(err) {
        return Err(failed);
    }
    match stored_artist(state, member_id, title).await {
        Ok(Some(details)) => {
            // Anything but the catalog's own failure (a database error
            // while Deezer stood in) is logged, not lost.
            if matches!(failed, ApiError::Internal) {
                tracing::warn!("Deezer could not stand in; the stored artist answers");
            }
            Ok((details, Some(FallbackDto::Stored)))
        }
        Ok(None) => Err(failed),
        Err(db_err) => {
            tracing::warn!(error = ?db_err, "the stored artist could not be read to stand in");
            Err(failed)
        }
    }
}

/// Artist `title` as Starr stored it, without a catalog read: the name it
/// was recorded under, its picture, and the recent albums kept while
/// someone follows the artist (`MusicBrainz` data only). No genres, no
/// disambiguation. `None` for an artist Starr never stored, and for one
/// known only by the name a member's follow sent (not read from the
/// catalog yet, or unknown to it) unless member `member_id` follows them:
/// that name is shown to nobody else.
async fn stored_artist(
    state: &AppState,
    member_id: i64,
    title: &CatalogRef,
) -> Result<Option<CatalogDetails>, ApiError> {
    let Some(key) = natural_key(title) else {
        return Ok(None);
    };
    let Some(item) = state
        .db
        .resolve_catalog_item(MediaKind::Artist, &[key])
        .await?
    else {
        return Ok(None);
    };
    if item.metadata.is_none()
        && !state
            .db
            .member_follows(member_id)
            .await?
            .iter()
            .any(|f| f.catalog_item_id == item.id)
    {
        return Ok(None);
    }
    let children = state
        .db
        .artist_releases(item.id)
        .await?
        .into_iter()
        .map(|release| Child::Album(Box::new(release_entry(release))))
        .collect();
    Ok(Some(CatalogDetails {
        entry: CatalogEntry {
            item: title.clone(),
            original_title: item.title.clone(),
            title: item.title,
            original_language: String::new(),
            overview: String::new(),
            release_date: None,
            poster: item.poster_path,
            backdrop: None,
            genre_ids: Vec::new(),
            rating: None,
            vote_count: 0,
            album: None,
            scene: None,
            podcast: None,
            label: None,
        },
        external_ids: Vec::new(),
        genres: Vec::new(),
        trailer: None,
        certifications: Vec::new(),
        watch_offers: Vec::new(),
        children,
        facts: starr_core::catalog::TitleFacts::default(),
    }))
}

/// What an album page shows: `MusicBrainz`'s album, or Deezer's (with
/// where its artist opens).
struct AlbumRead {
    details: CatalogDetails,
    /// Deezer's album only (`fallback` set): its artist's MBID once
    /// mapped, else Deezer's view of them.
    deezer_artist: Option<String>,
    fallback: Option<FallbackDto>,
}

/// The album page's album, by music's priority. `MusicBrainz` first: its
/// album, Deezer's standing in for a mapped one while `MusicBrainz`
/// fails. Deezer first: Deezer's for a mapped album, `MusicBrainz`'s when
/// it fails or for one not mapped. Deezer alone: Deezer's for a mapped
/// album, else `MusicBrainz`'s by lookup; no fallback either way.
async fn read_album_page(
    state: &AppState,
    catalog: &BrowsableCatalog,
    title: &CatalogRef,
) -> Result<AlbumRead, ApiError> {
    if catalog.deezer_first
        && let Some((deezer, id)) = mapped_deezer(state, DeezerKind::Album, title).await?
    {
        match deezer.album(id).await {
            Ok(found) => {
                let artist = deezer_artist_link(state, found.artist.as_ref()).await?;
                return Ok(AlbumRead {
                    details: found.details,
                    deezer_artist: artist,
                    fallback: Some(FallbackDto::DeezerFirst),
                });
            }
            Err(err) if catalog.deezer_alone() => return Err(adapter_error(&err)),
            Err(err) => tracing::warn!(error = %err, "Deezer's album failed; MusicBrainz answers"),
        }
    }
    let reader = if catalog.deezer_alone() {
        music_records(state).await?.catalog
    } else {
        open_catalog(state, catalog.instance_id).await?
    };
    match reader.details(title, LANGUAGE).await {
        Ok(details) => {
            follow_merge(state, DeezerKind::Album, title, &details.entry.item.id).await;
            Ok(AlbumRead {
                details,
                deezer_artist: None,
                fallback: None,
            })
        }
        Err(err) => {
            forget_if_deleted(state, DeezerKind::Album, title, &err).await;
            // Deezer first was asked already.
            if catalog.deezer_first {
                return Err(adapter_error(&err));
            }
            let found = deezer_album_for(state, title, &err).await?;
            let artist = deezer_artist_link(state, found.artist.as_ref()).await?;
            Ok(AlbumRead {
                details: found.details,
                deezer_artist: artist,
                fallback: Some(FallbackDto::MusicbrainzUnreachable),
            })
        }
    }
}

/// The `MusicBrainz` music records are read from (album requests, artist
/// and label follows), stored with its provenance: music's `MusicBrainz`
/// catalog, whatever its priority (requests take MBIDs), or, with Deezer
/// alone, `MusicBrainz` by lookups.
pub(crate) struct MusicRecords {
    pub(crate) catalog: AnyCatalog,
    /// Its service instance.
    instance_id: i64,
    /// The music category's default catalog, priority 1 (its relevance
    /// and cap).
    pub(crate) role: ServiceRole,
    /// Deezer is music's only catalog: `catalog` is the `MusicBrainz` for
    /// lookups (the admin's `MusicBrainz` service, which need not be a
    /// music catalog), asked by lookup and browse only, never by search.
    pub(crate) lookups_only: bool,
}

impl MusicRecords {
    /// Where facts read now come from, kept for `METADATA_TTL`.
    pub(crate) fn provenance(&self, now: chrono::DateTime<chrono::Utc>) -> Provenance<'_> {
        Provenance {
            adapter_type: starr_adapter_musicbrainz::DESCRIPTOR.type_id,
            instance_id: self.instance_id,
            fetched_at: now,
            expires_at: now + METADATA_TTL,
        }
    }
}

/// The music category's [`MusicRecords`].
pub(crate) async fn music_records(state: &AppState) -> Result<MusicRecords, ApiError> {
    let role = state
        .db
        .default_catalog(Category::Music)
        .await?
        .ok_or(ApiError::Conflict("requests.category_not_ready"))?;
    let musicbrainz = if role.adapter_type == starr_adapter_deezer::DESCRIPTOR.type_id {
        super::categories::music_catalog(state, starr_adapter_musicbrainz::DESCRIPTOR.type_id)
            .await?
            .map(|mb| mb.service_instance_id)
    } else {
        Some(role.service_instance_id)
    };
    let Some(instance_id) = musicbrainz else {
        let lookups = state
            .catalog
            .musicbrainz_lookups(&state.db)
            .await
            .map_err(|err| open_error(None, err))?;
        return Ok(MusicRecords {
            catalog: AnyCatalog::MusicBrainz(lookups.catalog),
            instance_id: lookups.instance_id,
            role,
            lookups_only: true,
        });
    };
    Ok(MusicRecords {
        catalog: open_catalog(state, instance_id).await?,
        instance_id,
        role,
        lookups_only: false,
    })
}

/// An album with artist, year, type, track count and the member's status.
#[utoipa::path(get, path = "/api/v1/albums/{id}", tag = "discover",
    params(("id" = String, Path, description = "Release-group MBID (lower case), as in `TitleCard.id`; or `deezer:<id>` for Deezer's read-only view (music with Deezer as a catalog only)")),
    responses(
        (status = 200, body = AlbumDetails),
        (status = 404, body = ErrorBody, description = "`discover.unavailable` (not entitled to music, or switched off), `catalog.not_found`"),
        (status = 409, body = ErrorBody, description = "`discover.not_ready` (switched on, but Discover is not ready there)"),
        (status = 503, body = ErrorBody, description = "`catalog.unavailable` (also while MusicBrainz asks Starr to slow down), unless Deezer stands in for an MBID mapped to it (200 with `fallback`)"),
        (status = 401, description = "`auth.unauthenticated`", body = ErrorBody),
        (status = 403, description = "`auth.forbidden` (admin session)", body = ErrorBody),
        (status = 500, body = ErrorBody),
    ))]
pub async fn album_details(
    MemberSession(session): MemberSession,
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<AlbumDetails>, ApiError> {
    let member_id = session.subject.id;
    if let Some(deezer_id) = starr_adapter_deezer::parse_id(&id) {
        return deezer_album(&state, member_id, deezer_id).await.map(Json);
    }
    let title = title_ref_or_404(MediaKind::Album, &id)?;
    let catalog = browsable(&state, member_id, Category::Music).await?;
    let AlbumRead {
        details,
        deezer_artist,
        fallback,
    } = read_album_page(&state, &catalog, &title).await?;
    // The count of the album shown, `MusicBrainz`'s or Deezer's (read
    // live, never stored); a count Starr stored goes first. Deezer's
    // edition may count differently: better that than a partly present
    // album shown as available.
    let tracks = details.entry.album.as_ref().and_then(|a| a.track_count);
    let found = album_status(&state, member_id, &title, tracks).await?;
    let release_group = uuid::Uuid::parse_str(&title.id).ok();
    let journeys = match release_group {
        Some(release_group) => MemberRequests::load(&state, member_id, None)
            .await?
            .album(release_group),
        None => Vec::new(),
    };
    let listenable = matches!(
        found.status,
        Availability::Available | Availability::PartiallyAvailable
    );
    let open_in = match release_group {
        Some(rg) if listenable => {
            let links = state.db.album_links(&[rg]).await?.remove(&rg);
            let users = OwnUserIds::load(&state, member_id).await?;
            open_in_links(links.unwrap_or_default(), &users)
        }
        _ => Vec::new(),
    };
    let entry = details.entry;
    let album = entry.album.unwrap_or_default();
    let (genres, attributions) = if fallback.is_some() {
        // Deezer's genres, as its own view shows them.
        let genres = details.genres.into_iter().map(|g| g.name).collect();
        (genres, Vec::new())
    } else if album.genres.is_empty() || catalog.deezer_alone() {
        (Vec::new(), Vec::new())
    } else {
        (album.genres, vec![Attribution::musicbrainz_genres()])
    };
    // The artist: MusicBrainz's credit, or Deezer's artist standing in
    // (its MBID once mapped). A request reads the credit by lookup.
    // Standing in, the request still goes by `MusicBrainz`, which knows
    // the album's artist.
    let (credits_artist, artist_id) = if fallback.is_some() {
        (true, deezer_artist)
    } else {
        (
            album.artist.is_some(),
            album.artist.map(|a| a.hyphenated().to_string()),
        )
    };
    Ok(Json(AlbumDetails {
        fallback,
        tracks: album.tracks.into_iter().map(Into::into).collect(),
        tracklist_release: album.tracklist_release.map(Into::into),
        label: album.label,
        // Deezer alone has no label pages.
        label_id: album
            .label_id
            .filter(|_| !catalog.deezer_alone())
            .map(|l| l.hyphenated().to_string()),
        genres,
        attributions,
        requestable: credits_artist && source_target(&state, Category::Music).await?.is_some(),
        id: title.id,
        category: Category::Music.into(),
        title: entry.title,
        artist: album.artist_credit,
        artist_id,
        year: entry.release_date.map(|d| d.year()),
        release_date: entry.release_date,
        release_type: album.primary_type.map(Into::into),
        secondary_types: album.secondary_types.into_iter().map(Into::into).collect(),
        track_count: album.track_count,
        disambiguation: entry.overview,
        cover: file_name(entry.poster),
        status: found.status.into(),
        requested_by_me: found.requested_by_me,
        open_in,
        journeys,
        musicbrainz_match: None,
        musicbrainz_id: None,
    }))
}

/// Whether `MusicBrainz` failed in a way Deezer may stand in for:
/// overloaded or unreachable, never "not there".
fn musicbrainz_down(err: &AdapterError) -> bool {
    matches!(
        err,
        AdapterError::Throttled { .. } | AdapterError::Transient(_)
    )
}

/// Deezer and the Deezer ID mapped to MBID `title` (of `kind`), when
/// `MusicBrainz` failed with `err` in a way Deezer may stand in for and
/// Deezer is a music catalog; `None` otherwise.
async fn stand_in(
    state: &AppState,
    kind: DeezerKind,
    title: &CatalogRef,
    err: &AdapterError,
) -> Result<Option<(starr_adapter_deezer::Deezer, u64)>, ApiError> {
    if !musicbrainz_down(err) {
        return Ok(None);
    }
    // Best effort: without it the page fails as `MusicBrainz` did.
    Ok(mapped_deezer(state, kind, title)
        .await
        .unwrap_or_else(|db_err| {
            tracing::warn!(error = ?db_err, "no Deezer mapping could be read to stand in");
            None
        }))
}

/// Deezer and the Deezer ID mapped to MBID `title` (of `kind`), when
/// Deezer is a music catalog and the MBID is mapped.
async fn mapped_deezer(
    state: &AppState,
    kind: DeezerKind,
    title: &CatalogRef,
) -> Result<Option<(starr_adapter_deezer::Deezer, u64)>, ApiError> {
    let Ok(mbid) = Uuid::parse_str(&title.id) else {
        return Ok(None);
    };
    let Some(id) = state.db.deezer_id_of(kind, mbid).await? else {
        return Ok(None);
    };
    let Some(role) =
        super::categories::music_catalog(state, starr_adapter_deezer::DESCRIPTOR.type_id).await?
    else {
        return Ok(None);
    };
    match open_catalog(state, role.service_instance_id).await {
        Ok(AnyCatalog::Deezer(deezer)) => Ok(Some((deezer, id))),
        Ok(_) => Ok(None),
        Err(open) => {
            tracing::warn!(error = ?open, "Deezer cannot be opened to stand in for MusicBrainz");
            Ok(None)
        }
    }
}

/// Deezer's album for release group `title`, read live, after
/// `MusicBrainz` failed with `err`: when Deezer may stand in and answers;
/// otherwise `err` as the page's answer.
async fn deezer_album_for(
    state: &AppState,
    title: &CatalogRef,
    err: &AdapterError,
) -> Result<starr_adapter_deezer::DeezerAlbum, ApiError> {
    let Some((deezer, id)) = stand_in(state, DeezerKind::Album, title, err).await? else {
        return Err(adapter_error(err));
    };
    deezer.album(id).await.map_err(|deezer_err| {
        tracing::warn!(error = %deezer_err, "Deezer cannot stand in for MusicBrainz either");
        adapter_error(err)
    })
}

/// Deezer's artist for artist `title` with their Deezer albums, read live,
/// after `MusicBrainz` (`reader`) failed with `err`: the albums mapped
/// carry their MBID, those `MusicBrainz` links by URL are mapped in one
/// lookup first (while it answers lookups). No genres: Deezer has none
/// for artists. Otherwise `err` as the page's answer.
async fn deezer_artist_for(
    state: &AppState,
    reader: &AnyCatalog,
    title: &CatalogRef,
    err: &AdapterError,
) -> Result<CatalogDetails, ApiError> {
    let Some((deezer, id)) = stand_in(state, DeezerKind::Artist, title, err).await? else {
        return Err(adapter_error(err));
    };
    deezer_artist_page(state, reader, &deezer, id)
        .await?
        .map_err(|deezer_err| {
            tracing::warn!(error = %deezer_err, "Deezer cannot stand in for MusicBrainz either");
            adapter_error(err)
        })
}

/// Deezer's artist `id` with their Deezer albums, read live: the albums
/// mapped carry their MBID, those `MusicBrainz` (`reader`) links by URL
/// are mapped in one lookup first. No genres. Deezer's failure as is.
async fn deezer_artist_page(
    state: &AppState,
    reader: &AnyCatalog,
    deezer: &starr_adapter_deezer::Deezer,
    id: u64,
) -> Result<Result<CatalogDetails, AdapterError>, ApiError> {
    let mut details = match deezer.artist(id).await {
        Ok(details) => details,
        Err(err) => return Ok(Err(err)),
    };
    let mut albums: Vec<CatalogEntry> = std::mem::take(&mut details.children)
        .into_iter()
        .filter_map(|child| match child {
            Child::Album(album) => Some(*album),
            Child::Season(_) | Child::Scene(_) => None,
        })
        .collect();
    if let AnyCatalog::MusicBrainz(mb) = reader {
        let ids: Vec<u64> = albums
            .iter()
            .filter_map(|a| starr_adapter_deezer::parse_id(&a.item.id))
            .collect();
        Resolver::albums_by_url_later(state.db.clone(), mb.clone(), state.clock.now(), ids);
    }
    swap_in_mbids(&state.db, &mut albums).await?;
    details.children = albums
        .into_iter()
        .map(|a| Child::Album(Box::new(a)))
        .collect();
    details.genres.clear();
    Ok(Ok(details))
}

/// Where Deezer's `artist` of a page standing in opens: their artist MBID
/// once mapped, else Deezer's view of them.
async fn deezer_artist_link(
    state: &AppState,
    artist: Option<&CatalogRef>,
) -> Result<Option<String>, ApiError> {
    let Some(artist) = artist else {
        return Ok(None);
    };
    let Some(id) = starr_adapter_deezer::parse_id(&artist.id) else {
        return Ok(None);
    };
    let mapped = state.db.deezer_mbids(&[], &[id]).await?;
    Ok(Some(mapped.get(&(DeezerKind::Artist, id)).map_or_else(
        || artist.id.clone(),
        |mbid| mbid.hyphenated().to_string(),
    )))
}

/// `MusicBrainz` answered MBID `title` with `answered`: another MBID when
/// it merged `title` into that one, which the Deezer titles mapped to
/// `title` now follow.
async fn follow_merge(state: &AppState, kind: DeezerKind, title: &CatalogRef, answered: &str) {
    if let (Ok(asked), Ok(merged)) = (Uuid::parse_str(&title.id), Uuid::parse_str(answered))
        && asked != merged
    {
        match state
            .db
            .remap_deezer_mbid(kind, asked, merged, state.clock.now())
            .await
        {
            Ok(0) => {}
            Ok(moved) => {
                tracing::info!(%asked, %merged, moved, "Deezer mappings follow a MusicBrainz merge");
            }
            // Best effort: the page answers all the same.
            Err(err) => tracing::warn!(error = %err, "Deezer mappings could not follow a merge"),
        }
    }
}

/// `MusicBrainz` no longer knows MBID `title` (`err` is "not found"): the
/// Deezer titles mapped to it are mapped afresh when next opened.
async fn forget_if_deleted(
    state: &AppState,
    kind: DeezerKind,
    title: &CatalogRef,
    err: &AdapterError,
) {
    if let (AdapterError::NotFound(_), Ok(mbid)) = (err, Uuid::parse_str(&title.id)) {
        match state.db.forget_deezer_mbid(kind, mbid).await {
            Ok(0) => {}
            Ok(gone) => {
                tracing::info!(%mbid, gone, "Deezer mappings of an MBID MusicBrainz no longer knows");
            }
            // Best effort: the page answers all the same.
            Err(err) => tracing::warn!(error = %err, "Deezer mappings of a deleted MBID stay"),
        }
    }
}

/// Deezer and the music category's own catalog, when the member may
/// browse music and Deezer is one of its catalogs; else nothing is found
/// by a `deezer:` id.
struct DeezerCatalog {
    relevance: Relevance,
    deezer: starr_adapter_deezer::Deezer,
    /// `MusicBrainz`, which maps Deezer's titles; `None` when it cannot be
    /// opened (the mapping is then unknown).
    musicbrainz: Option<MusicBrainz>,
}

async fn deezer_catalog(state: &AppState, member_id: i64) -> Result<DeezerCatalog, ApiError> {
    let catalog = browsable(state, member_id, Category::Music).await?;
    let role = super::categories::music_catalog(state, starr_adapter_deezer::DESCRIPTOR.type_id)
        .await?
        .ok_or(ApiError::NotFound("catalog.not_found"))?;
    let AnyCatalog::Deezer(deezer) = open_catalog(state, role.service_instance_id).await? else {
        return Err(ApiError::NotFound("catalog.not_found"));
    };
    let musicbrainz = match music_records(state).await {
        Ok(MusicRecords {
            catalog: AnyCatalog::MusicBrainz(mb),
            ..
        }) => Some(mb),
        Ok(_) => None,
        Err(err) => {
            tracing::warn!(error = ?err, "MusicBrainz cannot be opened; Deezer titles stay unmapped");
            None
        }
    };
    Ok(DeezerCatalog {
        relevance: catalog.relevance,
        deezer,
        musicbrainz,
    })
}

impl DeezerCatalog {
    fn resolver<'a>(&'a self, state: &'a AppState) -> Option<Resolver<'a>> {
        self.musicbrainz.as_ref().map(|mb| Resolver {
            db: &state.db,
            mb,
            now: state.clock.now(),
        })
    }
}

/// Deezer's album `id`, read live and kept nowhere, mapped to its release
/// group: when `MusicBrainz` knows it, the answer names the MBID (the web
/// opens that page, which can be requested); otherwise it is shown only,
/// never requestable (Lidarr takes MBIDs only).
async fn deezer_album(state: &AppState, member_id: i64, id: u64) -> Result<AlbumDetails, ApiError> {
    let catalog = deezer_catalog(state, member_id).await?;
    let found = catalog
        .deezer
        .album(id)
        .await
        .map_err(|e| adapter_error(&e))?;
    let matched = match catalog.resolver(state) {
        Some(resolver) => resolver.album(id, &found).await?,
        None => Match::Unknown,
    };
    let (musicbrainz_match, musicbrainz_id) = MusicBrainzMatchDto::of(matched);
    let genres = found.details.genres.into_iter().map(|g| g.name).collect();
    let entry = found.details.entry;
    let album = entry.album.unwrap_or_default();
    Ok(AlbumDetails {
        id: entry.item.id,
        category: Category::Music.into(),
        title: entry.title,
        artist: album.artist_credit,
        artist_id: found.artist.map(|a| a.id),
        year: entry.release_date.map(|d| d.year()),
        release_date: entry.release_date,
        release_type: album.primary_type.map(Into::into),
        secondary_types: album.secondary_types.into_iter().map(Into::into).collect(),
        track_count: album.track_count,
        disambiguation: String::new(),
        cover: file_name(entry.poster),
        status: AvailabilityDto::New,
        requested_by_me: false,
        requestable: false,
        journeys: Vec::new(),
        open_in: Vec::new(),
        tracks: album.tracks.into_iter().map(Into::into).collect(),
        tracklist_release: None,
        label: album.label,
        label_id: None,
        genres,
        attributions: Vec::new(),
        musicbrainz_match,
        musicbrainz_id,
        fallback: None,
    })
}

/// Deezer's artist `id` with their albums, read live and kept nowhere,
/// mapped to their `MusicBrainz` artist: when it knows them, the answer
/// names the MBID (the web opens that page); otherwise shown only (no
/// follow, no request), albums marked by the category's release types,
/// the mapped ones under their MBID.
async fn deezer_artist(
    state: &AppState,
    member_id: i64,
    id: u64,
) -> Result<ArtistDetails, ApiError> {
    let catalog = deezer_catalog(state, member_id).await?;
    let details = catalog
        .deezer
        .artist(id)
        .await
        .map_err(|e| adapter_error(&e))?;
    let mut entries: Vec<CatalogEntry> = details
        .children
        .into_iter()
        .filter_map(|child| match child {
            Child::Album(album) => Some(*album),
            Child::Season(_) | Child::Scene(_) => None,
        })
        .collect();
    let album_ids: Vec<u64> = entries
        .iter()
        .filter_map(|e| starr_adapter_deezer::parse_id(&e.item.id))
        .collect();
    let matched = match catalog.resolver(state) {
        Some(resolver) => resolver.artist(&catalog.deezer, id, &album_ids).await?,
        None => Match::Unknown,
    };
    let (musicbrainz_match, musicbrainz_id) = MusicBrainzMatchDto::of(matched);
    swap_in_mbids(&state.db, &mut entries).await?;
    let nothing_known = BTreeMap::new();
    let albums = entries
        .into_iter()
        .map(|album| discography_album(album, &catalog.relevance, &nothing_known))
        .collect();
    let entry = details.entry;
    Ok(ArtistDetails {
        id: entry.item.id,
        category: Category::Music.into(),
        name: entry.title,
        disambiguation: String::new(),
        cover: file_name(entry.poster),
        albums,
        requestable: false,
        journeys: Vec::new(),
        genres: Vec::new(),
        attributions: Vec::new(),
        musicbrainz_match,
        musicbrainz_id,
        fallback: None,
        show_all: false,
    })
}

/// A release (album, EP or single) on a label's page.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct LabelAlbum {
    /// Release-group MBID.
    id: String,
    title: String,
    /// The artist credit as printed (e.g. `A & B`).
    artist: String,
    /// The first credited artist's MBID, for the artist view.
    artist_id: Option<String>,
    year: Option<i32>,
    /// First release; partial dates count as their first day.
    release_date: Option<NaiveDate>,
    release_type: Option<ReleaseTypeDto>,
    /// Release-group MBID for `/api/v1/images/caa/{size}/{ref}`.
    cover: Option<String>,
    /// As on the album's own page: requested by anyone (never by whom),
    /// on its way, or (partially) in a music library; else `new`.
    status: AvailabilityDto,
    /// The member has an open request for it.
    requested_by_me: bool,
}

/// A music label with its own recent releases.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct LabelDetails {
    /// Label MBID.
    id: String,
    category: CategoryDto,
    name: String,
    /// `MusicBrainz`'s note telling same-named labels apart.
    disambiguation: String,
    /// `MusicBrainz`'s type name as it spells it (`Original Production`,
    /// `Imprint`, `Reissue Production`, ...).
    label_type: Option<String>,
    /// ISO 3166-1 code (or `XW` for worldwide).
    country: Option<String>,
    /// Years active: the first year, and the last once it ended.
    founded: Option<i32>,
    dissolved: Option<i32>,
    /// The label ended, also where no year is known.
    ended: bool,
    /// The member can follow it: music takes requests (a source is set),
    /// so its new releases can be requested.
    followable: bool,
    /// Of its newest releases (at most 200 read) those that count as its
    /// own: the category's release types, no secondary types, not "Various
    /// Artists"; each once, newest first, undated last.
    albums: Vec<LabelAlbum>,
}

/// A label and its recent releases: of its newest ones on `MusicBrainz`
/// (at most 200), those of the music category's release types without
/// secondary types and without "Various Artists" samplers, newest first.
/// Labels are never requested; each release opens its own view.
#[utoipa::path(get, path = "/api/v1/labels/{id}", tag = "discover",
    params(("id" = String, Path, description = "Label MBID (lower case), as in `TitleCard.id` or `AlbumDetails.labelId`")),
    responses(
        (status = 200, body = LabelDetails),
        (status = 404, body = ErrorBody, description = "`discover.unavailable` (not entitled to music, or switched off), `catalog.not_found`"),
        (status = 409, body = ErrorBody, description = "`discover.not_ready` (switched on, but Discover is not ready there)"),
        (status = 503, body = ErrorBody, description = "`catalog.unavailable` (also while MusicBrainz asks Starr to slow down)"),
        (status = 401, description = "`auth.unauthenticated`", body = ErrorBody),
        (status = 403, description = "`auth.forbidden` (admin session)", body = ErrorBody),
        (status = 500, body = ErrorBody),
    ))]
pub async fn label_details(
    MemberSession(session): MemberSession,
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<LabelDetails>, ApiError> {
    let member_id = session.subject.id;
    let title = title_ref_or_404(MediaKind::Label, &id)?;
    let catalog = browsable(&state, member_id, Category::Music).await?;
    // Labels are MusicBrainz's: Deezer-only music has none.
    if catalog.deezer_alone() {
        return Err(ApiError::NotFound("catalog.not_found"));
    }
    let details = open_catalog(&state, catalog.instance_id)
        .await?
        .details(&title, LANGUAGE)
        .await
        .map_err(|e| adapter_error(&e))?;
    // Each album as its own page shows it (anyone's requests, never by
    // whom; the music libraries): a few local queries per album.
    let mut albums = Vec::new();
    for entry in label_albums(&catalog.relevance, details.albums().cloned()) {
        let tracks = entry.album.as_ref().and_then(|a| a.track_count);
        let status = album_status(&state, member_id, &entry.item, tracks).await?;
        let album = entry.album.unwrap_or_default();
        albums.push(LabelAlbum {
            id: entry.item.id,
            title: entry.title,
            artist: album.artist_credit,
            artist_id: album.artist.map(|a| a.hyphenated().to_string()),
            year: entry.release_date.map(|d| d.year()),
            release_date: entry.release_date,
            release_type: album.primary_type.map(Into::into),
            cover: file_name(entry.poster),
            status: status.status.into(),
            requested_by_me: status.requested_by_me,
        });
    }
    let facts = details.facts.label.unwrap_or_default();
    let entry = details.entry;
    Ok(Json(LabelDetails {
        id: title.id,
        category: Category::Music.into(),
        name: entry.title,
        disambiguation: entry.overview,
        label_type: facts.label_type,
        country: facts.country,
        founded: facts.founded,
        dissolved: facts.dissolved,
        ended: facts.ended,
        followable: source_target(&state, Category::Music).await?.is_some(),
        albums,
    }))
}

/// What a member sees of album `title`: a unit of its artist, from its
/// acquisition, anyone's open requests (never by whom) and the music
/// consume services (by release group). An album nobody requested is new
/// unless a consume service has it (Starr does not read Lidarr from the
/// web process). `tracks` is the catalog's track count where the caller
/// has it (a count Starr stored goes first): fewer tracks in the library
/// are "partially available", as when a request for it is checked. With
/// no count at all, what the library has is "partially available" too,
/// rather than "available" where the album's own page may know better.
pub(crate) async fn album_status(
    state: &AppState,
    member_id: i64,
    title: &CatalogRef,
    tracks: Option<u32>,
) -> Result<MemberTitleStatus, ApiError> {
    let release_group = uuid::Uuid::parse_str(&title.id).ok();
    let presence = state
        .db
        .album_presence(Category::Music, release_group.as_slice())
        .await?;
    // Not requested: what the library has, by the same rule as a request.
    let unrequested = MemberTitleStatus {
        status: match rules::unit_availability(
            None,
            false,
            presence.unit(None, release_group),
            Some(rules::album_tracks(tracks)),
        ) {
            Availability::Requested => Availability::New,
            other => other,
        },
        requested_by_me: false,
        stage: None,
        seasons: Vec::new(),
        fetch_stopped: false,
    };
    let Some(item) = state
        .db
        .resolve_catalog_item(MediaKind::Album, natural_key(title).as_slice())
        .await?
    else {
        return Ok(unrequested);
    };
    let Some(artist) = item.parent_id else {
        return Ok(unrequested);
    };
    let facts = state.db.unit_facts(artist, member_id).await?;
    let Some(fact) = facts.iter().find(|f| f.catalog_item_id == item.id) else {
        return Ok(unrequested);
    };
    // The stored count first, else the caller's.
    let fact = UnitFacts {
        expected_episodes: fact.expected_episodes.or(tracks),
        ..*fact
    };
    Ok(MemberTitleStatus {
        status: availability(&fact, &presence),
        requested_by_me: fact.mine,
        stage: unit_stage(&fact, &presence),
        seasons: Vec::new(),
        fetch_stopped: false,
    })
}

fn unknown_album() -> ApiError {
    ApiError::Validation("requests.unknown_album")
}

/// The albums a request names, as catalog refs (deduplicated, in order).
fn wanted_albums(body: &CreateRequest) -> Result<Vec<CatalogRef>, ApiError> {
    let kind: MediaKind = body.kind.into();
    match kind {
        MediaKind::Album => {
            if body.albums.is_some() {
                return Err(ApiError::Validation("requests.albums_unexpected"));
            }
            Ok(vec![title_ref_or_404(kind, &body.title_id)?])
        }
        MediaKind::Artist => {
            let ids = body
                .albums
                .as_deref()
                .filter(|a| !a.is_empty())
                .ok_or(ApiError::Validation("requests.albums_required"))?;
            if ids.len() > MAX_ALBUMS {
                return Err(ApiError::Validation("requests.albums_required"));
            }
            let mut seen = BTreeSet::new();
            ids.iter()
                .filter(|id| seen.insert(id.as_str()))
                .map(|id| title_ref(MediaKind::Album, id).ok_or_else(unknown_album))
                .collect()
        }
        // A label is followed, never requested.
        MediaKind::Label => Err(ApiError::Validation("validation.kind")),
        MediaKind::Movie
        | MediaKind::Series
        | MediaKind::Scene
        | MediaKind::Performer
        | MediaKind::Studio
        | MediaKind::Podcast => Err(ApiError::Validation("requests.albums_unexpected")),
    }
}

/// A request's reads of `MusicBrainz` failed for another reason than "not
/// there": an overloaded or unreachable `MusicBrainz` (try again later).
fn musicbrainz_unreachable(err: &AdapterError) -> ApiError {
    if let AdapterError::Throttled { .. } | AdapterError::Transient(_) = err {
        tracing::warn!(error = %err, "MusicBrainz could not be read for a request");
        return ApiError::Unavailable("requests.musicbrainz_unreachable");
    }
    adapter_error(err)
}

/// Read the artist of request `title` (an artist, or an album naming its
/// first credited artist) and the `wanted` albums from the catalog, and
/// record them: the artist, and the albums under it. An album must be the
/// artist's: in its discography as loaded, or crediting it. An album
/// request reads by lookups only (the album, then the artist it credits),
/// which keep answering while `MusicBrainz` search is overloaded.
async fn record_albums(
    state: &AppState,
    title: &CatalogRef,
    wanted: &[CatalogRef],
) -> Result<(CatalogItem, Vec<CatalogItem>), ApiError> {
    let records = music_records(state).await?;
    let catalog = &records.catalog;
    // The album view's album, read in full (it has the track count).
    let mut read: Vec<CatalogEntry> = Vec::new();
    let artist_ref = match title.kind {
        MediaKind::Album => {
            let album = catalog
                .details(title, LANGUAGE)
                .await
                .map_err(|e| musicbrainz_unreachable(&e))?;
            let artist = album
                .entry
                .album
                .as_ref()
                .and_then(|a| a.artist)
                .ok_or_else(unknown_album)?;
            read.push(album.entry);
            CatalogRef {
                kind: MediaKind::Artist,
                id: artist.hyphenated().to_string(),
            }
        }
        _ => title.clone(),
    };
    let artist_mbid = uuid::Uuid::parse_str(&artist_ref.id).map_err(|_| unknown_album())?;
    let artist = if title.kind == MediaKind::Album {
        // The album credits the artist: the artist alone, by lookup. Without
        // a discography its picture is the album's cover.
        let mut artist = catalog
            .artist_alone(&artist_ref, LANGUAGE)
            .await
            .map_err(|e| musicbrainz_unreachable(&e))?;
        // An artist recorded before keeps its picture.
        let recorded = state
            .db
            .resolve_catalog_item(MediaKind::Artist, natural_key(&artist_ref).as_slice())
            .await?
            .and_then(|item| item.poster_path);
        artist.entry.poster = recorded.or_else(|| read.first().and_then(|a| a.poster.clone()));
        artist
    } else if records.lookups_only {
        // Lookups only: the whole discography by browse, never a search.
        read_artist(catalog, &artist_ref, Discography::All)
            .await
            .map_err(|e| musicbrainz_unreachable(&e))?
    } else {
        // The default view, as the artist page read it (cached); "Show
        // all" only if an album is not in it (cached too once the member
        // saw it).
        let relevance = music_relevance(&records.role);
        default_view(catalog, &artist_ref, &relevance)
            .await
            .map_err(|e| adapter_error(&e))?
    };
    let in_view = |details: &CatalogDetails, id: &str| details.albums().any(|a| a.item.id == id);
    let all = if wanted
        .iter()
        .all(|w| in_view(&artist, &w.id) || read.iter().any(|e| e.item.id == w.id))
    {
        None
    } else {
        Some(
            read_artist(catalog, &artist_ref, Discography::All)
                .await
                .map_err(|e| adapter_error(&e))?,
        )
    };
    let loaded: Vec<&CatalogEntry> = read
        .iter()
        .chain(artist.albums())
        .chain(all.iter().flat_map(CatalogDetails::albums))
        .collect();
    let wanted_groups: Vec<Uuid> = wanted
        .iter()
        .filter_map(|w| Uuid::parse_str(&w.id).ok())
        .collect();
    let present = match state
        .db
        .album_presence(Category::Music, &wanted_groups)
        .await?
    {
        TitlePresence::Albums(albums) => albums
            .into_iter()
            .filter(|(_, tracks)| *tracks > 0)
            .map(|(rg, _)| rg)
            .collect(),
        TitlePresence::NoService | TitlePresence::Absent | TitlePresence::Present(_) => {
            BTreeSet::new()
        }
    };
    let entries = wanted_entries(catalog, wanted, &loaded, artist_mbid, &present).await?;
    let now = state.clock.now();
    let provenance = records.provenance(now);
    let item = state
        .db
        .upsert_catalog_item(&artist, &provenance, now)
        .await?;
    let refs: Vec<&CatalogEntry> = entries.iter().collect();
    let albums = state
        .db
        .upsert_albums(item.id, &refs, &provenance, now)
        .await?;
    Ok((item, albums))
}

/// The `wanted` albums of artist `artist_mbid`: as `loaded` (the album
/// read, the discography as loaded), or else read alone, which must
/// credit the artist (beyond the discography's 300 albums). Those the
/// library has some of (`present`) get their track count.
async fn wanted_entries(
    catalog: &AnyCatalog,
    wanted: &[CatalogRef],
    loaded: &[&CatalogEntry],
    artist_mbid: Uuid,
    present: &BTreeSet<Uuid>,
) -> Result<Vec<CatalogEntry>, ApiError> {
    let mut entries = Vec::with_capacity(wanted.len());
    let mut counts_left = MAX_TRACK_COUNTS;
    for want in wanted {
        if let Some(entry) = loaded.iter().find(|e| e.item.id == want.id) {
            let mut entry = (*entry).clone();
            if counts_left > 0 && count_tracks(catalog, &mut entry, present).await {
                counts_left -= 1;
            }
            entries.push(entry);
            continue;
        }
        let album = match catalog.details(want, LANGUAGE).await {
            Ok(album) => album,
            Err(AdapterError::NotFound(_)) => return Err(unknown_album()),
            Err(err) => return Err(adapter_error(&err)),
        };
        if !album
            .external_ids
            .contains(&ExternalId::MbArtist(artist_mbid))
        {
            return Err(unknown_album());
        }
        entries.push(album.entry);
    }
    Ok(entries)
}

/// The track count of album `entry` when the library has some of it
/// (`present`) and the discography carried none (its lists never do): its
/// own read, as its page has it. Without one the album counts as partly
/// there, so a failed read only loses the "already available" skip.
/// Whether it asked the catalog.
async fn count_tracks(
    catalog: &AnyCatalog,
    entry: &mut CatalogEntry,
    present: &BTreeSet<Uuid>,
) -> bool {
    let Some(facts) = entry.album.as_mut() else {
        return false;
    };
    let in_library = Uuid::parse_str(&entry.item.id).is_ok_and(|rg| present.contains(&rg));
    if facts.track_count.is_some() || !in_library {
        return false;
    }
    match catalog.details(&entry.item, LANGUAGE).await {
        Ok(album) => facts.track_count = album.entry.album.and_then(|a| a.track_count),
        Err(err) => tracing::warn!(error = %err, "an album's track count could not be read"),
    }
    true
}

/// Request albums: one request of the artist with one item per album,
/// admitted per album by the member's mode, an earlier refusal and a
/// shared acquisition like seasons. Albums that are available or already
/// requested by the member are skipped.
pub(crate) async fn create_album_request(
    state: &AppState,
    session: &Session,
    body: CreateRequest,
    mode: RequestMode,
) -> Result<CreatedRequest, ApiError> {
    if body.seasons.is_some() {
        return Err(ApiError::Validation("requests.seasons_unexpected"));
    }
    let kind: MediaKind = body.kind.into();
    let title = title_ref_or_404(kind, &body.title_id)?;
    let wanted = wanted_albums(&body)?;
    let source = ready_source(state, Category::Music, kind).await?;
    let (artist, albums) = record_albums(state, &title, &wanted).await?;
    let member_id = session.subject.id;
    let units: Vec<Unit> = albums
        .iter()
        .map(|a| Unit {
            catalog_item_id: a.id,
            season_number: None,
        })
        .collect();
    // An album credited to two artists is stored once, under the artist it
    // was first requested through: its facts are that artist's.
    let parents: BTreeSet<i64> = albums
        .iter()
        .map(|a| a.parent_id.unwrap_or(artist.id))
        .collect();
    let mut facts = Vec::new();
    for parent in parents {
        facts.extend(state.db.unit_facts(parent, member_id).await?);
    }
    let release_groups: Vec<uuid::Uuid> = facts.iter().filter_map(|f| f.release_group).collect();
    let presence = state
        .db
        .album_presence(Category::Music, &release_groups)
        .await?;
    let (units, skipped) = split_known(&facts, &presence, units);
    if units.is_empty() {
        if body.follow {
            // Nothing left to request, but "follow the artist" holds.
            follow_known_artist(state, session, &artist).await?;
        }
        let all_available = skipped.iter().all(|s| s.reason == SkipReason::Available);
        return Err(ApiError::Conflict(if all_available {
            "requests.already_available"
        } else {
            "requests.already_requested"
        }));
    }
    let actor = starr_db::requests::Actor {
        trigger: starr_db::requests::EventTrigger::Member,
        name: &session.subject.username,
    };
    let created = state
        .db
        .create_request(
            &NewRequest {
                member_id,
                catalog_item_id: artist.id,
                // Albums first released in the last 30 days or later come
                // by the follow (those asked for here are not asked again).
                follow: if body.follow {
                    RequestFollow::Start {
                        cutoff: artist_cutoff(state),
                    }
                } else {
                    RequestFollow::No
                },
                units: &units,
                mode,
                source: &source,
            },
            actor,
            state.clock.now(),
        )
        .await
        .map_err(|err| match err {
            starr_db::DbError::RequestOpen => ApiError::Conflict("requests.already_requested"),
            starr_db::DbError::AlreadyAvailable => ApiError::Conflict("requests.already_available"),
            other => other.into(),
        })?;
    let requested: Vec<&str> = albums
        .iter()
        .filter(|a| units.iter().any(|u| u.catalog_item_id == a.id))
        .map(|a| a.title.as_str())
        .collect();
    audit_session(
        state,
        session,
        "request.create",
        Some(&artist.title),
        Some(json!({
            "requestId": created.request_id,
            "albums": requested,
            "state": created.state.as_str(),
        })),
    )
    .await?;
    if created.submit {
        enqueue_submit(state).await?;
    }
    if body.follow {
        keep_recent_albums(state, &artist).await?;
        enqueue_check(state).await?;
    }
    notifications::enqueue_due(state).await?;
    let request = my_request(state, member_id, created.request_id).await?;
    Ok(CreatedRequest { request, skipped })
}
