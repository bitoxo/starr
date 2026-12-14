//! The music relevance applied to Deezer's album charts (Discover's charts
//! lane and the admin's preview of it). The chart carries each album's
//! record type (a compilation is one); its Deezer genres say whether it
//! is music at all (an album Deezer files under no genre, as it does many
//! audio dramas and audiobooks, is left out of the charts) and what else
//! it is (Kids as audio drama, Films/Games as soundtrack, ...), and the
//! chart does not carry them. They are read per album in the background,
//! paced so searches keep most of the budget, and remembered in memory
//! only for a day (Deezer's terms: no local copies).

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use chrono::{DateTime, TimeDelta, Utc};
use starr_adapter_deezer::{AlbumGenres, Deezer};
use starr_core::adapters::AdapterError;
use starr_core::catalog::{CatalogEntry, Relevance, SecondaryType};

use crate::clock::Clock;

/// Albums the charts lane shows at most.
pub(crate) const CHART_LANE: usize = 50;

/// How long an album's genres are remembered.
const GENRES_FOR: TimeDelta = TimeDelta::days(1);

/// Albums remembered at most (a chart is 100; a few charts' worth).
const KNOWN_CAP: usize = 1000;

/// The pause between two background reads: at most one a second, under a
/// third of a web process's Deezer budget (3.5 a second in split mode, 5
/// alone), so searches keep the rest.
const READ_PACE: Duration = Duration::from_secs(1);

/// What Deezer's genres say about each chart album, by Deezer service and
/// album id, in memory only; and whether a background read runs.
#[derive(Debug, Default)]
pub(crate) struct ChartKinds {
    known: Mutex<HashMap<(i64, u64), Known>>,
    reading: Arc<AtomicBool>,
}

#[derive(Debug, Clone)]
struct Known {
    genres: AlbumGenres,
    read_at: DateTime<Utc>,
}

impl Known {
    fn fresh(&self, now: DateTime<Utc>) -> bool {
        now >= self.read_at && now - self.read_at < GENRES_FOR
    }
}

/// The albums of a chart a view shows, and the ones whose genres are to be
/// read.
#[derive(Debug, PartialEq)]
struct Selection {
    shown: Vec<CatalogEntry>,
    unknown: Vec<u64>,
}

/// The chart `entries` that `relevance` admits, in chart order, at most
/// [`CHART_LANE`], with `known` telling what is known of an album's
/// genres. An album the record type the chart carries leaves out is out;
/// one whose genres are known shows only when Deezer files it under a
/// genre and the kinds they stand for are admitted. One whose genres are
/// not known yet (`unknown`, in chart order) shows in its place only while
/// the albums known to be admitted cannot fill the lane, so a chart that
/// is mostly known shows no unchecked newcomers.
fn select(
    entries: Vec<CatalogEntry>,
    relevance: &Relevance,
    known: impl Fn(u64) -> Option<AlbumGenres>,
) -> Selection {
    let mut unknown = Vec::new();
    // Each admitted album, and whether its genres are still unknown.
    let mut admitted: Vec<(CatalogEntry, bool)> = Vec::new();
    for entry in entries {
        let facts = entry.album.as_ref();
        let primary = facts.and_then(|a| a.primary_type);
        let charted = facts.map_or(&[][..], |a| a.secondary_types.as_slice());
        // Left out by what the chart says: no need for its genres.
        if !relevance.admits_album(primary, charted) {
            continue;
        }
        let Some(id) = starr_adapter_deezer::parse_id(&entry.item.id) else {
            admitted.push((entry, false));
            continue;
        };
        if let Some(genres) = known(id) {
            let kinds: Vec<SecondaryType> = charted.iter().copied().chain(genres.kinds).collect();
            if genres.has_genre && relevance.admits_album(primary, &kinds) {
                admitted.push((entry, false));
            }
        } else {
            unknown.push(id);
            admitted.push((entry, true));
        }
    }
    let checked = admitted.iter().filter(|(_, open)| !open).count();
    let shown = admitted
        .into_iter()
        .filter(|(_, open)| checked < CHART_LANE || !open)
        .map(|(entry, _)| entry)
        .take(CHART_LANE)
        .collect();
    Selection { shown, unknown }
}

impl ChartKinds {
    /// What is known of `key` at `now`; `None` when it has to be read.
    fn get(&self, key: (i64, u64), now: DateTime<Utc>) -> Option<AlbumGenres> {
        let known = self.known.lock().unwrap_or_else(PoisonError::into_inner);
        known
            .get(&key)
            .filter(|k| k.fresh(now))
            .map(|k| k.genres.clone())
    }

    /// Remember `genres` for `key`, read at `now`. When full, expired
    /// albums go first, then the one read longest ago.
    fn remember(&self, key: (i64, u64), genres: AlbumGenres, now: DateTime<Utc>) {
        let mut known = self.known.lock().unwrap_or_else(PoisonError::into_inner);
        if known.len() >= KNOWN_CAP && !known.contains_key(&key) {
            known.retain(|_, k| k.fresh(now));
            if known.len() >= KNOWN_CAP
                && let Some(oldest) = known
                    .iter()
                    .min_by_key(|(_, k)| k.read_at)
                    .map(|(key, _)| *key)
            {
                known.remove(&oldest);
            }
        }
        known.insert(
            key,
            Known {
                genres,
                read_at: now,
            },
        );
    }

    /// The chart `entries` of Deezer service `instance` the lane shows with
    /// `relevance` ([`select`]). The albums whose genres are not known yet
    /// are read in the background (one run at a time per process), so later
    /// views judge them by their genres too.
    pub(crate) fn admitted(
        self: &Arc<Self>,
        deezer: &Deezer,
        instance: i64,
        clock: &Clock,
        relevance: &Relevance,
        entries: Vec<CatalogEntry>,
    ) -> Vec<CatalogEntry> {
        let now = clock.now();
        let Selection { shown, unknown } =
            select(entries, relevance, |id| self.get((instance, id), now));
        if !unknown.is_empty() {
            self.read_later(deezer.clone(), instance, clock.clone(), unknown);
        }
        shown
    }

    /// Read the genres of albums `ids` one after another in the background,
    /// unless a read runs already. An album Deezer does not know counts as
    /// filed under no genre. Other failures are not remembered (a later
    /// view tries again); a refusal, the quota or an answer Starr cannot
    /// read (a bot challenge, say, which would garble every read after it)
    /// end the run.
    fn read_later(self: &Arc<Self>, deezer: Deezer, instance: i64, clock: Clock, ids: Vec<u64>) {
        if self.reading.swap(true, Ordering::AcqRel) {
            return;
        }
        let this = Arc::clone(self);
        tokio::spawn(async move {
            let _done = Reading(Arc::clone(&this.reading));
            let mut first = true;
            for id in ids {
                if this.get((instance, id), clock.now()).is_some() {
                    continue;
                }
                if !first {
                    tokio::time::sleep(READ_PACE).await;
                }
                first = false;
                let genres = match deezer.album_genres(id).await {
                    Ok(genres) => genres,
                    Err(AdapterError::NotFound(_)) => AlbumGenres {
                        has_genre: false,
                        kinds: Vec::new(),
                    },
                    Err(
                        err @ (AdapterError::Throttled { .. }
                        | AdapterError::Rejected(_)
                        | AdapterError::Unknown(_)),
                    ) => {
                        tracing::debug!(error = %err, "Deezer stops the charts' genre reads");
                        return;
                    }
                    Err(err) => {
                        tracing::debug!(error = %err, album = id, "a chart album's genres are unknown");
                        continue;
                    }
                };
                this.remember((instance, id), genres, clock.now());
            }
        });
    }
}

/// Marks the background read as ended when dropped (also on a panic).
struct Reading(Arc<AtomicBool>);

impl Drop for Reading {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

#[cfg(test)]
mod tests {
    use chrono::TimeZone;
    use starr_core::catalog::{AlbumFacts, CatalogRef, MediaKind, ReleaseType};

    use super::*;

    fn start() -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 12, 14, 12, 0, 0).unwrap()
    }

    fn music() -> AlbumGenres {
        AlbumGenres {
            has_genre: true,
            kinds: Vec::new(),
        }
    }

    fn unfiled() -> AlbumGenres {
        AlbumGenres {
            has_genre: false,
            kinds: Vec::new(),
        }
    }

    fn story() -> AlbumGenres {
        AlbumGenres {
            has_genre: true,
            kinds: vec![SecondaryType::AudioDrama],
        }
    }

    /// A chart album `deezer:<id>` of `primary` type.
    fn album(id: u64, primary: ReleaseType) -> CatalogEntry {
        CatalogEntry {
            item: CatalogRef {
                kind: MediaKind::Album,
                id: starr_adapter_deezer::item_id(id),
            },
            original_title: String::new(),
            title: format!("Album {id}"),
            original_language: String::new(),
            overview: String::new(),
            release_date: None,
            poster: None,
            backdrop: None,
            genre_ids: Vec::new(),
            rating: None,
            vote_count: 0,
            album: Some(AlbumFacts {
                primary_type: Some(primary),
                ..AlbumFacts::default()
            }),
            scene: None,
            podcast: None,
            label: None,
        }
    }

    fn ids(entries: &[CatalogEntry]) -> Vec<u64> {
        entries
            .iter()
            .filter_map(|e| starr_adapter_deezer::parse_id(&e.item.id))
            .collect()
    }

    #[test]
    fn known_albums_show_by_their_genres_and_unknown_ones_while_the_lane_is_short() {
        let relevance = Relevance::music_default();
        let entries = vec![
            album(1, ReleaseType::Album),
            album(2, ReleaseType::Album),
            album(3, ReleaseType::Single),
            album(4, ReleaseType::Album),
            album(5, ReleaseType::Ep),
            album(6, ReleaseType::Album),
        ];
        let known = |id| match id {
            1 => Some(unfiled()),
            2 | 6 => Some(music()),
            4 => Some(story()),
            _ => None,
        };
        let picked = select(entries, &relevance, known);
        // No genre and an audio drama go, the single goes without a read;
        // the unknown EP shows (the lane is short) and is to be read.
        assert_eq!(ids(&picked.shown), [2, 5, 6]);
        assert_eq!(picked.unknown, [5]);
    }

    #[test]
    fn unknown_albums_wait_while_known_ones_fill_the_lane() {
        let relevance = Relevance::music_default();
        let count = u64::try_from(CHART_LANE).unwrap() + 10;
        let entries: Vec<CatalogEntry> = (1..=count)
            .map(|id| album(id, ReleaseType::Album))
            .collect();
        // Albums 3 and 7 are new to the chart; the rest are known music.
        let known = |id| (id != 3 && id != 7).then(music);
        let picked = select(entries, &relevance, known);
        assert_eq!(picked.shown.len(), CHART_LANE);
        let shown = ids(&picked.shown);
        assert!(!shown.contains(&3) && !shown.contains(&7), "{shown:?}");
        assert_eq!(shown[..3], [1, 2, 4]);
        assert_eq!(picked.unknown, [3, 7]);
        // One known album fewer than the lane: the newcomers show in place.
        let entries: Vec<CatalogEntry> = (1..=u64::try_from(CHART_LANE).unwrap() + 1)
            .map(|id| album(id, ReleaseType::Album))
            .collect();
        let picked = select(entries, &relevance, |id| (id != 3 && id != 7).then(music));
        assert_eq!(ids(&picked.shown)[..4], [1, 2, 3, 4]);
        assert_eq!(picked.shown.len(), CHART_LANE);
        // Exactly a lane of known albums: the newcomer waits.
        let entries: Vec<CatalogEntry> = (1..=u64::try_from(CHART_LANE).unwrap() + 1)
            .map(|id| album(id, ReleaseType::Album))
            .collect();
        let picked = select(entries, &relevance, |id| (id != 3).then(music));
        assert!(!ids(&picked.shown).contains(&3));
        assert_eq!(picked.shown.len(), CHART_LANE);
        assert_eq!(picked.unknown, [3]);
    }

    #[test]
    fn genres_are_remembered_for_a_day() {
        let memo = ChartKinds::default();
        memo.remember((1, 7), story(), start());
        memo.remember((1, 8), unfiled(), start());
        assert_eq!(
            memo.get((1, 7), start() + TimeDelta::hours(23)),
            Some(story())
        );
        assert_eq!(memo.get((1, 8), start()), Some(unfiled()));
        // Another Deezer service knows nothing of it.
        assert_eq!(memo.get((2, 7), start()), None);
        assert_eq!(memo.get((1, 7), start() + TimeDelta::days(1)), None);
        // A clock set back: read again.
        assert_eq!(memo.get((1, 7), start() - TimeDelta::minutes(1)), None);
    }

    #[test]
    fn a_full_memo_lets_the_oldest_go() {
        let memo = ChartKinds::default();
        for n in 0..KNOWN_CAP {
            let id = u64::try_from(n).unwrap();
            let at = start() + TimeDelta::seconds(i64::try_from(n).unwrap());
            memo.remember((1, id), music(), at);
        }
        let later = start() + TimeDelta::hours(1);
        memo.remember((1, 5000), music(), later);
        assert_eq!(memo.known.lock().unwrap().len(), KNOWN_CAP);
        assert_eq!(memo.get((1, 0), later), None);
        assert_eq!(memo.get((1, 1), later), Some(music()));
        assert_eq!(memo.get((1, 5000), later), Some(music()));
    }
}
