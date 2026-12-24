//! A member's plays, arranged for mixes.

use std::cell::OnceCell;

use chrono::{DateTime, Datelike, NaiveDate, NaiveDateTime, TimeDelta, Timelike, Weekday};
use serde::{Deserialize, Serialize};
use starr_core::listening::TimeZone;
use starr_core::plays::MIN_HEARD_MS;

use crate::corners::Taste;
use crate::library::Library;
use crate::statements::Phase;

/// With fewer plays of tracks the household has, a mix would be guesswork ...
pub const MIN_PLAYS: usize = 200;

/// ... and with fewer artists it would not be taste: one album heard a
/// hundred times is none. Only leading artists count.
pub const MIN_ARTISTS: usize = 25;

/// One play of a track.
#[derive(Clone, Copy)]
pub struct Play {
    /// Unix seconds.
    pub at: i64,
    pub track: i64,
    /// How long it was heard, if it comes from a streaming history: those
    /// list what was skipped, too. `None` for a play a music server reported,
    /// which decides for itself what is one.
    pub streamed_ms: Option<u32>,
}

/// Names no track: what a member listens to stays out of logs.
impl std::fmt::Debug for Play {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Play(..)")
    }
}

/// A quarter of a member's day, though not a quarter of 24 hours.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PartOfDay {
    /// From 5 to 12.
    Morning,
    /// From 12 to 17.
    Afternoon,
    /// From 17 to 22.
    Evening,
    /// From 22 to 5, and all of it belongs to the day it began on.
    Night,
}

/// The hour a listening day begins: before it, people are still up.
const DAY_BEGINS: u32 = 5;

impl PartOfDay {
    fn of(hour: u32) -> Self {
        match hour {
            DAY_BEGINS..12 => Self::Morning,
            12..17 => Self::Afternoon,
            17..22 => Self::Evening,
            _ => Self::Night,
        }
    }
}

/// A member's plays of tracks in the [`Library`], by their own calendar.
pub struct History<'a> {
    pub(crate) library: &'a Library,
    pub(crate) zone: &'a TimeZone,
    /// The earliest first.
    plays: Vec<Heard>,
    /// When each song was first played at all, hardly heard ones (skipped)
    /// included, Unix seconds; `i64::MAX` if never.
    first_touched: Vec<i64>,
    /// Songs with plays that no longer count, since the member said that
    /// their artist was a phase.
    set_aside: Vec<bool>,
    /// Of those, the ones without a play that counts.
    forgotten: Vec<bool>,
    /// What the plays up to a time say about the member's taste, once it was
    /// asked for.
    pub(crate) taste: OnceCell<(i64, Taste)>,
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Heard {
    pub(crate) at: i64,
    pub(crate) song: u32,
    pub(crate) year: i32,
    pub(crate) month: u32,
    pub(crate) hour: u32,
}

impl Heard {
    pub(crate) fn part(&self) -> PartOfDay {
        PartOfDay::of(self.hour)
    }
}

/// Names no track, like [`Play`].
impl std::fmt::Debug for History<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "History({} plays)", self.plays.len())
    }
}

impl<'a> History<'a> {
    /// `plays` may come in any order. Those of tracks that are not in the
    /// library are left out, like everything that was hardly heard.
    pub fn new(
        library: &'a Library,
        zone: &'a TimeZone,
        plays: impl IntoIterator<Item = Play>,
    ) -> Self {
        Self::with_phases(library, zone, plays, &[])
    }

    /// [`Self::new`], but what was played of some artists up to a time
    /// does not count. The songs remain known to the member: none of them is
    /// one they never heard.
    pub fn with_phases(
        library: &'a Library,
        zone: &'a TimeZone,
        plays: impl IntoIterator<Item = Play>,
        phases: &[Phase],
    ) -> Self {
        // Until when the plays of each song do not count.
        let mut from_phase: Vec<Option<i64>> = vec![None; library.song_count()];
        for phase in phases {
            for (until, is_theirs) in from_phase.iter_mut().zip(library.by(&phase.artist)) {
                if is_theirs {
                    *until = (*until).max(Some(phase.until));
                }
            }
        }
        let mut set_aside = vec![false; library.song_count()];
        let mut first_touched = vec![i64::MAX; library.song_count()];
        let mut counted: Vec<(i64, u32)> = plays
            .into_iter()
            .filter_map(|play| {
                let song = library.song_of(play.track)?;
                let first = &mut first_touched[song as usize];
                *first = (*first).min(play.at);
                let heard = play.streamed_ms.is_none_or(|ms| ms >= MIN_HEARD_MS);
                if !heard || library.song(song).unwanted {
                    return None;
                }
                if Some(play.at) <= from_phase[song as usize] {
                    set_aside[song as usize] = true;
                    return None;
                }
                Some((play.at, song))
            })
            .collect();
        let mut forgotten = set_aside.clone();
        for (_, song) in &counted {
            forgotten[*song as usize] = false;
        }
        counted.sort_unstable();
        // One play that two sources describe differently.
        counted.dedup();

        let mut plays = Vec::with_capacity(counted.len());
        if let (Some((first, _)), Some((last, _))) = (counted.first(), counted.last()) {
            let mut rest = counted.as_slice();
            for span in zone.spans(*first, *last) {
                let (within, after) =
                    rest.split_at(rest.partition_point(|(at, _)| *at < span.until));
                rest = after;
                plays.extend(within.iter().map(|&(at, song)| {
                    let local = at_offset(at, span.offset_seconds);
                    Heard {
                        at,
                        song,
                        year: local.year(),
                        month: local.month(),
                        hour: local.hour(),
                    }
                }));
            }
        }
        Self {
            library,
            zone,
            plays,
            first_touched,
            set_aside,
            forgotten,
            taste: OnceCell::new(),
        }
    }

    /// The plays up to and including `now`.
    pub(crate) fn until(&self, now: i64) -> &[Heard] {
        &self.plays[..self.plays.partition_point(|play| play.at <= now)]
    }

    /// Whether the member played the song at all by `now`, even if they
    /// skipped it at once.
    pub(crate) fn touched(&self, song: u32, now: i64) -> bool {
        self.first_touched
            .get(song as usize)
            .is_some_and(|first| *first <= now)
    }

    /// Whether some of the song's plays do not count, as those of a phase.
    pub(crate) fn has_set_aside(&self, song: u32) -> bool {
        self.set_aside[song as usize]
    }

    /// Whether the member played the song in a phase and not since: nothing
    /// counts for it, but it is none they never played.
    pub(crate) fn forgot(&self, song: u32) -> bool {
        self.forgotten[song as usize]
    }

    /// The member's clock at a time.
    pub(crate) fn local(&self, at: i64) -> NaiveDateTime {
        local(self.zone, at)
    }
}

/// The clock of a time zone at a time.
pub(crate) fn local(zone: &TimeZone, at: i64) -> NaiveDateTime {
    let span = zone.spans(at, at).first().copied();
    at_offset(at, span.map_or(0, |span| span.offset_seconds))
}

fn at_offset(at: i64, offset_seconds: i32) -> NaiveDateTime {
    DateTime::from_timestamp(at.saturating_add(i64::from(offset_seconds)), 0)
        .unwrap_or_default()
        .naive_utc()
}

/// A part of one day.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct DayPart {
    day: NaiveDate,
    pub(crate) part: PartOfDay,
}

impl DayPart {
    pub(crate) fn of(local: NaiveDateTime) -> Self {
        let day = local.checked_sub_signed(TimeDelta::hours(i64::from(DAY_BEGINS)));
        Self {
            day: day.unwrap_or(local).date(),
            part: PartOfDay::of(local.hour()),
        }
    }

    /// The listening day it belongs to.
    pub(crate) const fn day(self) -> NaiveDate {
        self.day
    }

    pub(crate) fn weekday(self) -> Weekday {
        self.day.weekday()
    }
}

/// The weeks since 1970, each beginning on Monday.
pub(crate) fn week(day: NaiveDate) -> i64 {
    // 1970-01-01 was a Thursday.
    (day.signed_duration_since(NaiveDate::default()).num_days() + 3).div_euclid(7)
}
