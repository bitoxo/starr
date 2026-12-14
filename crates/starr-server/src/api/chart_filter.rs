//! The music relevance applied to Deezer's album charts (Discover's charts
//! lane and the admin's preview of it). The chart carries each album's
//! record type (a compilation is one); what else an album is, its Deezer
//! genres say (Kids as audio drama, Films/Games as soundtrack, ...), and
//! the chart does not carry them. They are read per album in the
//! background, paced so searches keep most of the budget, and
//! remembered in memory only for a day (Deezer's terms: no local copies);
//! until they are known an album is shown.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use chrono::{DateTime, TimeDelta, Utc};
use starr_adapter_deezer::Deezer;
use starr_core::adapters::AdapterError;
use starr_core::catalog::{CatalogEntry, Relevance, SecondaryType};

use crate::clock::Clock;

/// Albums the charts lane shows at most.
pub(crate) const CHART_LANE: usize = 50;

/// How long an album's kinds are remembered.
const KINDS_FOR: TimeDelta = TimeDelta::days(1);

/// Albums remembered at most (a chart is 100; a few charts' worth).
const KNOWN_CAP: usize = 1000;

/// The pause between two background reads: at most one a second, under a
/// third of a web process's Deezer budget (3.5 a second in split mode, 5
/// alone), so searches keep the rest.
const READ_PACE: Duration = Duration::from_secs(1);

/// What Deezer's genres make each chart album, by Deezer service and album
/// id, in memory only; and whether a background read runs.
#[derive(Debug, Default)]
pub(crate) struct ChartKinds {
    known: Mutex<HashMap<(i64, u64), Known>>,
    reading: Arc<AtomicBool>,
}

#[derive(Debug, Clone)]
struct Known {
    kinds: Vec<SecondaryType>,
    read_at: DateTime<Utc>,
}

impl Known {
    fn fresh(&self, now: DateTime<Utc>) -> bool {
        now >= self.read_at && now - self.read_at < KINDS_FOR
    }
}

impl ChartKinds {
    /// What is known of `key` at `now`; `None` when it has to be read.
    fn get(&self, key: (i64, u64), now: DateTime<Utc>) -> Option<Vec<SecondaryType>> {
        let known = self.known.lock().unwrap_or_else(PoisonError::into_inner);
        known
            .get(&key)
            .filter(|k| k.fresh(now))
            .map(|k| k.kinds.clone())
    }

    /// Remember `kinds` for `key`, read at `now`. When full, expired
    /// albums go first, then the one read longest ago.
    fn remember(&self, key: (i64, u64), kinds: Vec<SecondaryType>, now: DateTime<Utc>) {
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
                kinds,
                read_at: now,
            },
        );
    }

    /// The chart `entries` of Deezer service `instance` that `relevance`
    /// admits, in chart order, at most [`CHART_LANE`]: by the record type
    /// the chart carries and the kinds their genres are known to make them;
    /// an album whose genres are not known yet is judged by its record type
    /// alone. The unknown ones are read in the background (one read at a
    /// time per process), so later views leave out what they turn out to be.
    pub(crate) fn admitted(
        self: &Arc<Self>,
        deezer: &Deezer,
        instance: i64,
        clock: &Clock,
        relevance: &Relevance,
        entries: Vec<CatalogEntry>,
    ) -> Vec<CatalogEntry> {
        let now = clock.now();
        let mut unknown = Vec::new();
        let admitted = entries
            .into_iter()
            .filter(|entry| {
                let facts = entry.album.as_ref();
                let primary = facts.and_then(|a| a.primary_type);
                let charted = facts.map_or(&[][..], |a| a.secondary_types.as_slice());
                // Left out by what the chart says: no need for its genres.
                if !relevance.admits_album(primary, charted) {
                    return false;
                }
                let Some(id) = starr_adapter_deezer::parse_id(&entry.item.id) else {
                    return true;
                };
                if let Some(known) = self.get((instance, id), now) {
                    let kinds: Vec<SecondaryType> = charted.iter().copied().chain(known).collect();
                    relevance.admits_album(primary, &kinds)
                } else {
                    unknown.push(id);
                    true
                }
            })
            .take(CHART_LANE)
            .collect();
        if !unknown.is_empty() {
            self.read_later(deezer.clone(), instance, clock.clone(), unknown);
        }
        admitted
    }

    /// Read the kinds of albums `ids` one after another in the background,
    /// unless a read runs already. An album Deezer does not know counts as
    /// none of the kinds, as does an answer Starr cannot read (it would fail
    /// again); other failures are not remembered (the next view tries
    /// again), and a refusal or the quota ends the run.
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
                match deezer.album_genre_types(id).await {
                    Ok(kinds) => this.remember((instance, id), kinds, clock.now()),
                    Err(AdapterError::NotFound(_) | AdapterError::Unknown(_)) => {
                        this.remember((instance, id), Vec::new(), clock.now());
                    }
                    Err(err @ (AdapterError::Throttled { .. } | AdapterError::Rejected(_))) => {
                        tracing::debug!(error = %err, "Deezer stops the charts' genre reads");
                        return;
                    }
                    Err(err) => {
                        tracing::debug!(error = %err, album = id, "a chart album's genres are unknown");
                    }
                }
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

    use super::*;

    fn start() -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 12, 14, 12, 0, 0).unwrap()
    }

    #[test]
    fn kinds_are_remembered_for_a_day() {
        let memo = ChartKinds::default();
        memo.remember((1, 7), vec![SecondaryType::AudioDrama], start());
        memo.remember((1, 8), Vec::new(), start());
        assert_eq!(
            memo.get((1, 7), start() + TimeDelta::hours(23)),
            Some(vec![SecondaryType::AudioDrama])
        );
        assert_eq!(memo.get((1, 8), start()), Some(Vec::new()));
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
            memo.remember((1, id), Vec::new(), at);
        }
        let later = start() + TimeDelta::hours(1);
        memo.remember((1, 5000), Vec::new(), later);
        assert_eq!(memo.known.lock().unwrap().len(), KNOWN_CAP);
        assert_eq!(memo.get((1, 0), later), None);
        assert_eq!(memo.get((1, 1), later), Some(Vec::new()));
        assert_eq!(memo.get((1, 5000), later), Some(Vec::new()));
    }
}
