//! Mapping Deezer albums and artists to `MusicBrainz` IDs when a member
//! opens them, never by name: a stored mapping first, then `MusicBrainz`'s
//! URL relations to the Deezer page (one URL lookup), then, for albums,
//! the barcode Deezer lists (one search, read live and never stored), and,
//! for artists, the single artist credited on one of their mapped albums.
//!
//! Only the mapping is kept (`deezer_mapping`): the MBID, or "not found"
//! with a time to try again (sooner for new albums, which usually reach
//! `MusicBrainz` within days). Lookups keep answering while
//! `MusicBrainz` search is overloaded, if slowly, so they get the time
//! they need; the barcode search gives up fast and the mapping stays
//! unknown (nothing is stored) when a step could not be asked.

use std::collections::{BTreeSet, HashMap};
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use chrono::{DateTime, NaiveDate, TimeDelta, Utc};
use starr_adapter_deezer::{Deezer, DeezerAlbum};
use starr_adapter_musicbrainz::{MusicBrainz, URL_BATCH, UrlLinks};
use starr_core::adapters::AdapterError;
use starr_core::catalog::{Catalog, CatalogEntry, CatalogRef, ExternalId, MediaKind};
use starr_db::deezer::{DeezerKind, DeezerMapping, MappingMethod};
use starr_db::{Database, DbError};
use uuid::Uuid;

use crate::heard_artists::is_down;

/// Longest the barcode search may take: `MusicBrainz` search is the first
/// thing to fail under load (503 after some seconds), so the member does
/// not wait for it.
pub const BARCODE_WAIT: Duration = Duration::from_secs(4);

/// How long a "not found" holds for an album Deezer dates within the last
/// [`NEW_ALBUM_DAYS`] days, and for everything else.
const RETRY_NEW: TimeDelta = TimeDelta::days(1);
const RETRY_OLD: TimeDelta = TimeDelta::days(14);
const NEW_ALBUM_DAYS: i64 = 60;

/// Mapped albums an artist's credit is tried on at most.
const CREDIT_CANDIDATES: usize = 3;

/// Releases linked to one Deezer album whose release group is looked up
/// at most.
const RELEASE_LOOKUPS: usize = 3;

/// Whether `MusicBrainz` knows a Deezer title.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Match {
    /// The release group or artist it is.
    Found(Uuid),
    /// Not (yet): tried again later.
    NotFound,
    /// `MusicBrainz` could not be asked now; nothing was stored.
    Unknown,
}

/// When to try a "not found" again: a day for an album Deezer dates within
/// the last 60 days (or in the future), 14 days for older albums, undated
/// ones and artists.
#[must_use]
pub fn retry_after(
    now: DateTime<Utc>,
    kind: DeezerKind,
    released: Option<NaiveDate>,
) -> DateTime<Utc> {
    let new = kind == DeezerKind::Album
        && released.is_some_and(|d| (now.date_naive() - d).num_days() < NEW_ALBUM_DAYS);
    now + if new { RETRY_NEW } else { RETRY_OLD }
}

/// The Deezer page `MusicBrainz` links: `https://www.deezer.com/<kind>/<id>`.
#[must_use]
pub fn deezer_url(kind: DeezerKind, id: u64) -> String {
    let path = match kind {
        DeezerKind::Album => "album",
        DeezerKind::Artist => "artist",
    };
    format!("https://www.deezer.com/{path}/{id}")
}

/// A URL lookup that failed: an answer of another shape is worth a
/// warning (the mapping would never work), a busy `MusicBrainz` is not.
fn url_lookup_failed(err: &AdapterError) {
    if let AdapterError::Unknown(_) = err {
        tracing::warn!(error = %err, "MusicBrainz URL lookup answered in another shape");
    } else {
        tracing::debug!(error = %err, "MusicBrainz URL lookup failed");
    }
}

/// Whether `upc` is a barcode `MusicBrainz` can be asked for (digits).
fn is_barcode(upc: &str) -> bool {
    !upc.is_empty() && upc.bytes().all(|b| b.is_ascii_digit())
}

/// The one element of `set`, if it has exactly one.
fn single(set: &BTreeSet<Uuid>) -> Option<Uuid> {
    let mut it = set.iter();
    match (it.next(), it.next()) {
        (Some(one), None) => Some(*one),
        _ => None,
    }
}

/// The links of the Deezer page `url` among `links`, matched by the
/// Deezer ID in `resource` (`MusicBrainz` may spell the URL otherwise).
fn links_of<'a>(links: &'a [UrlLinks], url: &str) -> Option<&'a UrlLinks> {
    let key = deezer_page(url)?;
    links
        .iter()
        .find(|l| deezer_page(&l.resource).is_some_and(|k| k == key))
}

/// The kind and ID of a Deezer page URL (`…deezer.com/[xx/]album/<id>`).
fn deezer_page(url: &str) -> Option<(&str, u64)> {
    let rest = url.split_once("deezer.com/")?.1.split(['?', '#']).next()?;
    let mut parts = rest.rsplit('/');
    let id = parts.next()?.parse().ok()?;
    let kind = parts.next().filter(|k| matches!(*k, "album" | "artist"))?;
    Some((kind, id))
}

fn album_ref(mbid: Uuid) -> CatalogRef {
    CatalogRef {
        kind: MediaKind::Album,
        id: mbid.hyphenated().to_string(),
    }
}

/// The one release group `links` names: directly, or through the release
/// groups of its releases (a lookup each, a few at most). `Err` when a
/// lookup failed and nothing else named one; `Ok(None)` for none or
/// several.
async fn release_group(
    mb: &MusicBrainz,
    links: &UrlLinks,
    lookups: usize,
) -> Result<Option<Uuid>, AdapterError> {
    if !links.release_groups.is_empty() {
        return Ok(single(&links.release_groups));
    }
    let mut groups = BTreeSet::new();
    let mut failed = None;
    for release in links.releases.iter().take(lookups) {
        match mb.release_group_of(*release).await {
            Ok(group) => {
                groups.insert(group);
            }
            Err(err) => failed = Some(err),
        }
    }
    match (single(&groups), failed) {
        (Some(group), _) => Ok(Some(group)),
        (None, Some(err)) if groups.is_empty() => Err(err),
        (None, _) => Ok(None),
    }
}

/// The artist release group `group` credits, if it credits exactly one.
async fn sole_artist(mb: &MusicBrainz, group: Uuid) -> Result<Option<Uuid>, AdapterError> {
    let details = mb.details(&album_ref(group), "en-US").await?;
    let artists: BTreeSet<Uuid> = details
        .external_ids
        .iter()
        .filter_map(|id| match id {
            ExternalId::MbArtist(a) => Some(*a),
            _ => None,
        })
        .collect();
    Ok(single(&artists))
}

/// Release lookups one background mapping of the charts makes at most, so
/// it costs `MusicBrainz` a few requests, not one per album.
pub const CHART_RELEASE_LOOKUPS: usize = 5;

/// How often the charts' albums are mapped in the background at most:
/// every Discover view reads the charts, but only the first view in this
/// time asks `MusicBrainz` (the web process's budget is for pages).
pub const CHART_MAPPING_EVERY: TimeDelta = TimeDelta::minutes(10);

/// Longest a member waits for a mapping when opening a Deezer title:
/// a URL lookup and a release lookup at 7–9 s each under load, plus the
/// barcode search. Past it the mapping is unknown for now.
pub const RESOLVE_WAIT: Duration = Duration::from_secs(20);

/// The release groups `MusicBrainz` links a Deezer album to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinkedGroups {
    pub groups: BTreeSet<Uuid>,
    /// Not every linked release was read: there may be others.
    pub partial: bool,
}

impl LinkedGroups {
    /// The one group a stored mapping names.
    #[must_use]
    pub fn one(group: Uuid) -> Self {
        Self {
            groups: BTreeSet::from([group]),
            partial: false,
        }
    }
}

/// Maps Deezer titles over the music category's `MusicBrainz`, storing
/// what it finds at `now`.
#[derive(Debug)]
pub struct Resolver<'a> {
    pub db: &'a Database,
    pub mb: &'a MusicBrainz,
    pub now: DateTime<Utc>,
}

impl Resolver<'_> {
    /// The stored mapping of `id`, if it still holds.
    async fn stored(&self, kind: DeezerKind, id: u64) -> Result<Option<Match>, DbError> {
        Ok(self
            .db
            .deezer_mappings(kind, &[id])
            .await?
            .remove(&id)
            .filter(|m| m.holds_at(self.now))
            .map(|m| m.mbid.map_or(Match::NotFound, Match::Found)))
    }

    /// Store that `id` is `mbid`, found by `method`.
    pub async fn found(
        &self,
        kind: DeezerKind,
        id: u64,
        mbid: Uuid,
        method: MappingMethod,
    ) -> Result<Match, DbError> {
        self.db
            .record_deezer_mapping(kind, id, &DeezerMapping::found(mbid, method, self.now))
            .await?;
        Ok(Match::Found(mbid))
    }

    /// Store that `MusicBrainz` does not have `id`, as far as `method`
    /// can tell.
    async fn not_found(
        &self,
        kind: DeezerKind,
        id: u64,
        method: MappingMethod,
        released: Option<NaiveDate>,
    ) -> Result<Match, DbError> {
        let retry = retry_after(self.now, kind, released);
        self.db
            .record_deezer_mapping(kind, id, &DeezerMapping::not_found(method, self.now, retry))
            .await?;
        Ok(Match::NotFound)
    }

    /// [`Self::album_now`] within [`RESOLVE_WAIT`].
    pub async fn album(&self, id: u64, album: &DeezerAlbum) -> Result<Match, DbError> {
        tokio::time::timeout(RESOLVE_WAIT, self.album_now(id, album))
            .await
            .unwrap_or(Ok(Match::Unknown))
    }

    /// [`Self::artist_now`] within [`RESOLVE_WAIT`].
    pub async fn artist(&self, deezer: &Deezer, id: u64, albums: &[u64]) -> Result<Match, DbError> {
        tokio::time::timeout(RESOLVE_WAIT, self.artist_now(deezer, id, albums))
            .await
            .unwrap_or(Ok(Match::Unknown))
    }

    /// Map Deezer album `id` (`album`, read live) to its release group.
    async fn album_now(&self, id: u64, album: &DeezerAlbum) -> Result<Match, DbError> {
        if let Some(known) = self.stored(DeezerKind::Album, id).await? {
            return Ok(known);
        }
        let url = deezer_url(DeezerKind::Album, id);
        let mut unanswered = false;
        let mut found = None;
        match self.mb.url_links(std::slice::from_ref(&url)).await {
            Ok(links) => {
                if let Some(links) = links_of(&links, &url) {
                    match release_group(self.mb, links, RELEASE_LOOKUPS).await {
                        Ok(group) => found = group.map(|g| (g, MappingMethod::Url)),
                        Err(err) => {
                            tracing::debug!(error = %err, "a release of a Deezer album could not be read");
                            unanswered = true;
                        }
                    }
                }
            }
            Err(err) => {
                url_lookup_failed(&err);
                unanswered = true;
            }
        }
        if found.is_none()
            && let Some(upc) = album.upc.as_ref().filter(|u| is_barcode(u))
        {
            // While MusicBrainz pauses Starr no search is asked (the
            // client would refuse it unsent anyway): the mapping stays
            // unknown and is tried again on the next open.
            if self.mb.paused() {
                tracing::debug!("MusicBrainz pauses Starr; no barcode search");
                return Ok(Match::Unknown);
            }
            let asked = tokio::time::timeout(
                BARCODE_WAIT,
                self.mb.barcode_release_groups(std::slice::from_ref(upc)),
            )
            .await;
            match asked {
                Ok(Ok(groups)) => {
                    found = groups
                        .get(upc)
                        .and_then(single)
                        .map(|g| (g, MappingMethod::Barcode));
                }
                Ok(Err(err)) => {
                    tracing::debug!(error = %err, "MusicBrainz barcode search failed");
                    unanswered = true;
                }
                Err(_) => {
                    tracing::debug!("MusicBrainz barcode search too slow");
                    unanswered = true;
                }
            }
        }
        let Some((group, method)) = found else {
            if unanswered {
                return Ok(Match::Unknown);
            }
            let method = if album.upc.as_deref().is_some_and(is_barcode) {
                MappingMethod::Barcode
            } else {
                MappingMethod::Url
            };
            return self
                .not_found(
                    DeezerKind::Album,
                    id,
                    method,
                    album.details.entry.release_date,
                )
                .await;
        };
        let found = self.found(DeezerKind::Album, id, group, method).await?;
        self.credit_artist(album, group).await?;
        Ok(found)
    }

    /// A mapped album's single credited artist, the same on both sides,
    /// maps the Deezer artist (unless it is mapped already). The release
    /// group's lookup is what its album page reads next (cached), so this
    /// costs little; when it fails, the artist is mapped another time.
    async fn credit_artist(&self, album: &DeezerAlbum, group: Uuid) -> Result<(), DbError> {
        let [artist] = album.credited.as_slice() else {
            return Ok(());
        };
        if let Some(Match::Found(_)) = self.stored(DeezerKind::Artist, *artist).await? {
            return Ok(());
        }
        match sole_artist(self.mb, group).await {
            Ok(Some(mbid)) => {
                self.found(DeezerKind::Artist, *artist, mbid, MappingMethod::Credit)
                    .await?;
            }
            Ok(None) => {}
            Err(err) => {
                tracing::debug!(error = %err, "the credit of a mapped album could not be read");
            }
        }
        Ok(())
    }

    /// Map those of Deezer albums `ids` that are not mapped yet by their
    /// URL relations alone, in one lookup for up to [`URL_BATCH`] of them
    /// (the rest wait for another time): an album `MusicBrainz` links to
    /// one release group, directly or (with `release_lookups` > 0) through
    /// its releases, at most `release_lookups` release lookups in all, is
    /// stored.
    /// Nothing is stored for the others (their barcode was not asked), and
    /// nothing is asked while `MusicBrainz` pauses Starr.
    pub async fn albums_by_url(&self, ids: &[u64], release_lookups: usize) -> Result<(), DbError> {
        if self.mb.paused() {
            return Ok(());
        }
        let known = self.db.deezer_mappings(DeezerKind::Album, ids).await?;
        let open: Vec<u64> = ids
            .iter()
            .copied()
            .filter(|id| !known.get(id).is_some_and(|m| m.holds_at(self.now)))
            .take(URL_BATCH)
            .collect();
        if open.is_empty() {
            return Ok(());
        }
        let urls: Vec<String> = open
            .iter()
            .map(|id| deezer_url(DeezerKind::Album, *id))
            .collect();
        let links = match self.mb.url_links(&urls).await {
            Ok(links) => links,
            Err(err) => {
                url_lookup_failed(&err);
                return Ok(());
            }
        };
        let mut lookups_left = release_lookups;
        for (id, url) in open.iter().zip(&urls) {
            let Some(found) = links_of(&links, url) else {
                continue;
            };
            let group = if found.release_groups.is_empty() {
                // Linked to releases (Deezer pages usually are): their
                // release group by lookup, while the run has lookups left.
                let needed = found.releases.len().min(RELEASE_LOOKUPS);
                if needed == 0 || needed > lookups_left || self.mb.paused() {
                    continue;
                }
                lookups_left -= needed;
                match release_group(self.mb, found, needed).await {
                    Ok(group) => group,
                    Err(err) => {
                        tracing::debug!(error = %err, "a release of a Deezer album could not be read");
                        None
                    }
                }
            } else {
                single(&found.release_groups)
            };
            if let Some(group) = group {
                self.found(DeezerKind::Album, *id, group, MappingMethod::Url)
                    .await?;
            }
        }
        Ok(())
    }

    /// The release groups `MusicBrainz` links the Deezer pages of albums
    /// `ids` to (at most [`URL_BATCH`]), each by one URL lookup for all and
    /// a few release lookups. Asked anew whatever is stored, and nothing is
    /// stored: whoever misses an album looks more often than a page opened
    /// by chance. Albums without a link are left out.
    pub async fn groups_by_url(
        &self,
        ids: &[u64],
    ) -> Result<HashMap<u64, LinkedGroups>, AdapterError> {
        let mut found = HashMap::new();
        if ids.is_empty() {
            return Ok(found);
        }
        let urls: Vec<String> = ids
            .iter()
            .map(|id| deezer_url(DeezerKind::Album, *id))
            .collect();
        let links = self.mb.url_links(&urls).await?;
        for (id, url) in ids.iter().zip(&urls) {
            let Some(links) = links_of(&links, url) else {
                continue;
            };
            let mut groups = links.release_groups.clone();
            let mut partial = false;
            if groups.is_empty() {
                partial = links.releases.len() > RELEASE_LOOKUPS;
                for release in links.releases.iter().take(RELEASE_LOOKUPS) {
                    match self.mb.release_group_of(*release).await {
                        Ok(group) => {
                            groups.insert(group);
                        }
                        Err(err) if is_down(&err) => return Err(err),
                        // One unreadable release does not cost the others.
                        Err(err) => {
                            tracing::debug!(code = err.code(), "a linked release cannot be read");
                            partial = true;
                        }
                    }
                }
            }
            if !groups.is_empty() {
                found.insert(*id, LinkedGroups { groups, partial });
            }
        }
        Ok(found)
    }

    /// [`Self::albums_by_url`] (URL relations only) in the background:
    /// the page that asks does not wait for `MusicBrainz` (which may be
    /// slow just then); the albums found show mapped from the next read on.
    pub fn albums_by_url_later(db: Database, mb: MusicBrainz, now: DateTime<Utc>, ids: Vec<u64>) {
        tokio::spawn(albums_by_url_owned(db, mb, now, ids, 0));
    }

    /// The charts' albums `ids` mapped in the background like
    /// [`Self::albums_by_url_later`], plus up to [`CHART_RELEASE_LOOKUPS`]
    /// release lookups, unless the last run started through `last` (its
    /// start) is less than [`CHART_MAPPING_EVERY`] ago: then nothing is
    /// asked.
    pub fn chart_albums_later(
        last: &Mutex<Option<DateTime<Utc>>>,
        db: Database,
        mb: MusicBrainz,
        now: DateTime<Utc>,
        ids: Vec<u64>,
    ) {
        {
            let mut last = last.lock().unwrap_or_else(PoisonError::into_inner);
            if last.is_some_and(|t| now - t < CHART_MAPPING_EVERY) {
                tracing::debug!("the charts were mapped a short while ago; none started");
                return;
            }
            *last = Some(now);
        }
        tokio::spawn(albums_by_url_owned(db, mb, now, ids, CHART_RELEASE_LOOKUPS));
    }

    /// Map Deezer artist `id` to its artist: their URL relation, else the
    /// single credit of one of `albums` (their Deezer albums in Deezer's
    /// order) that is mapped, by a stored mapping or the same URL lookup
    /// (albums mapped that way are stored as well).
    async fn artist_now(&self, deezer: &Deezer, id: u64, albums: &[u64]) -> Result<Match, DbError> {
        if let Some(known) = self.stored(DeezerKind::Artist, id).await? {
            return Ok(known);
        }
        let albums: Vec<u64> = albums.iter().copied().take(URL_BATCH - 1).collect();
        let artist_url = deezer_url(DeezerKind::Artist, id);
        let urls: Vec<String> = std::iter::once(deezer_url(DeezerKind::Artist, id))
            .chain(albums.iter().map(|a| deezer_url(DeezerKind::Album, *a)))
            .collect();
        let mut unanswered = false;
        let links = match self.mb.url_links(&urls).await {
            Ok(links) => links,
            Err(err) => {
                url_lookup_failed(&err);
                unanswered = true;
                Vec::new()
            }
        };
        if let Some(artist) = links_of(&links, &artist_url).and_then(|l| single(&l.artists)) {
            return self
                .found(DeezerKind::Artist, id, artist, MappingMethod::Url)
                .await;
        }
        // Their mapped albums: stored ones first, then those the lookup found.
        let mapped = self.db.deezer_mappings(DeezerKind::Album, &albums).await?;
        let group_of = |album: &u64| mapped.get(album).and_then(|m| m.mbid);
        let mut candidates: Vec<(u64, Option<Uuid>)> = albums
            .iter()
            .filter_map(|a| group_of(a).map(|g| (*a, Some(g))))
            .collect();
        candidates.extend(
            albums
                .iter()
                .filter(|a| group_of(a).is_none())
                .filter(|a| links_of(&links, &deezer_url(DeezerKind::Album, **a)).is_some())
                .map(|a| (*a, None)),
        );
        let mut tried = false;
        for (album, group) in candidates.into_iter().take(CREDIT_CANDIDATES) {
            tried = true;
            match self.credit_of(deezer, &links, id, album, group).await? {
                Ok(Some(artist)) => {
                    return self
                        .found(DeezerKind::Artist, id, artist, MappingMethod::Credit)
                        .await;
                }
                Ok(None) => {}
                Err(err) => {
                    tracing::debug!(error = %err, "an album's credit could not be read");
                    unanswered = true;
                }
            }
        }
        if unanswered {
            return Ok(Match::Unknown);
        }
        let method = if tried {
            MappingMethod::Credit
        } else {
            MappingMethod::Url
        };
        self.not_found(DeezerKind::Artist, id, method, None).await
    }

    /// The `MusicBrainz` artist Deezer `album` gives artist `artist`: when
    /// Deezer credits `artist` alone and the album's release group
    /// (`group`, or found by the URL `links`, then stored) credits one
    /// artist alone.
    async fn credit_of(
        &self,
        deezer: &Deezer,
        links: &[UrlLinks],
        artist: u64,
        album: u64,
        group: Option<Uuid>,
    ) -> Result<Result<Option<Uuid>, AdapterError>, DbError> {
        let credited = match deezer.album(album).await {
            Ok(found) => found.credited,
            Err(err) => return Ok(Err(err)),
        };
        if credited != [artist] {
            return Ok(Ok(None));
        }
        if let Some(group) = group {
            return Ok(sole_artist(self.mb, group).await);
        }
        let Some(found) = links_of(links, &deezer_url(DeezerKind::Album, album)) else {
            return Ok(Ok(None));
        };
        // One release lookup per candidate: the member waits for this page.
        let group = match release_group(self.mb, found, 1).await {
            Ok(Some(group)) => group,
            Ok(None) => return Ok(Ok(None)),
            Err(err) => return Ok(Err(err)),
        };
        self.found(DeezerKind::Album, album, group, MappingMethod::Url)
            .await?;
        Ok(sole_artist(self.mb, group).await)
    }
}

/// [`Resolver::albums_by_url`] on owned values.
async fn albums_by_url_owned(
    db: Database,
    mb: MusicBrainz,
    now: DateTime<Utc>,
    ids: Vec<u64>,
    release_lookups: usize,
) {
    let resolver = Resolver {
        db: &db,
        mb: &mb,
        now,
    };
    if let Err(err) = resolver.albums_by_url(&ids, release_lookups).await {
        tracing::warn!(error = %err, "Deezer albums could not be mapped");
    }
}

/// Give every Deezer album and artist among `entries` that is mapped its
/// MBID (one read for all), so it behaves like a `MusicBrainz` title;
/// a title that appears twice that way (two Deezer editions of one
/// release group) is kept once, where it first appears.
pub async fn swap_in_mbids(db: &Database, entries: &mut Vec<CatalogEntry>) -> Result<(), DbError> {
    let ids = |kind: MediaKind| -> Vec<u64> {
        entries
            .iter()
            .filter(|e| e.item.kind == kind)
            .filter_map(|e| starr_adapter_deezer::parse_id(&e.item.id))
            .collect()
    };
    let (albums, artists) = (ids(MediaKind::Album), ids(MediaKind::Artist));
    if albums.is_empty() && artists.is_empty() {
        return Ok(());
    }
    let mbids = db.deezer_mbids(&albums, &artists).await?;
    let mut swapped = BTreeSet::new();
    for entry in entries.iter_mut() {
        let kind = match entry.item.kind {
            MediaKind::Album => DeezerKind::Album,
            MediaKind::Artist => DeezerKind::Artist,
            _ => continue,
        };
        if let Some(mbid) =
            starr_adapter_deezer::parse_id(&entry.item.id).and_then(|id| mbids.get(&(kind, id)))
        {
            entry.item.id = mbid.hyphenated().to_string();
            swapped.insert((entry.item.kind, entry.item.id.clone()));
        }
    }
    if !swapped.is_empty() {
        let mut seen = BTreeSet::new();
        entries.retain(|e| {
            let key = (e.item.kind, e.item.id.clone());
            !swapped.contains(&key) || seen.insert(key)
        });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use chrono::TimeZone;

    use super::*;

    fn now() -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 12, 13, 12, 0, 0).unwrap()
    }

    #[test]
    fn new_albums_are_tried_again_after_a_day_everything_else_after_two_weeks() {
        let day = |y, m, d| NaiveDate::from_ymd_opt(y, m, d);
        let album = |released| retry_after(now(), DeezerKind::Album, released);
        assert_eq!(album(day(2026, 12, 10)), now() + TimeDelta::days(1));
        // 59 days ago is new, 60 days is not.
        assert_eq!(album(day(2026, 10, 15)), now() + TimeDelta::days(1));
        assert_eq!(album(day(2026, 10, 14)), now() + TimeDelta::days(14));
        // Announced for later: new.
        assert_eq!(album(day(2027, 1, 20)), now() + TimeDelta::days(1));
        assert_eq!(album(day(1997, 5, 21)), now() + TimeDelta::days(14));
        assert_eq!(album(None), now() + TimeDelta::days(14));
        assert_eq!(
            retry_after(now(), DeezerKind::Artist, day(2026, 12, 10)),
            now() + TimeDelta::days(14)
        );
    }

    #[test]
    fn deezer_pages_are_linked_by_their_canonical_url() {
        assert_eq!(
            deezer_url(DeezerKind::Album, 302_127),
            "https://www.deezer.com/album/302127"
        );
        assert_eq!(
            deezer_url(DeezerKind::Artist, 27),
            "https://www.deezer.com/artist/27"
        );
    }

    #[test]
    fn deezer_pages_match_by_kind_and_id() {
        assert_eq!(
            deezer_page("https://www.deezer.com/album/9000"),
            Some(("album", 9000))
        );
        assert_eq!(
            deezer_page("http://deezer.com/en/artist/27?utm=x"),
            Some(("artist", 27))
        );
        assert_eq!(deezer_page("https://www.deezer.com/track/1"), None);
        assert_eq!(deezer_page("https://example.com/album/1"), None);
        assert!(is_barcode("0724385522925"));
        assert!(!is_barcode("0724 385"));
    }

    #[test]
    fn only_a_single_match_counts() {
        let a = Uuid::from_u128(1);
        let b = Uuid::from_u128(2);
        assert_eq!(single(&BTreeSet::new()), None);
        assert_eq!(single(&BTreeSet::from([a])), Some(a));
        assert_eq!(single(&BTreeSet::from([a, b])), None);
    }
}
