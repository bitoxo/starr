//! The first three steps: which songs a family can choose from, and how well
//! each fits.

use std::collections::{BTreeMap, HashMap};

use chrono::{NaiveDate, TimeDelta};

use crate::history::{DayPart, Heard, History};
use crate::library::Library;
use crate::pipeline::{Edition, Editions};
use crate::recipe::{MAX_TRACKS, Source};
use crate::seed::scramble;
use crate::title::{About, Period, Reason};
use crate::{around, corners, for_occasion, never_heard};

/// On repeat looks at the latest plays, first at so few ...
///
/// Plays and not days, so that a quiet month or a holiday does not empty the
/// mix. Only plays of tracks in the library are counted here, and that can be
/// as few as a fifth of all.
const REPEAT_FIRST_WINDOW: usize = 500;

/// ... and at twice as many each time until enough songs were played so often
/// among them. Twice can be chance.
const REPEAT_MIN_PLAYS: u32 = 3;

/// Nothing older is something a member "can't stop playing": after half a year
/// without it they did.
const REPEAT_MAX_AGE_SECONDS: i64 = 180 * DAY_SECONDS;

/// A period counts as "back then" once it is over for so long. Before that it
/// would be much like On repeat.
const PAST_MIN_AGE: TimeDelta = TimeDelta::days(180);

/// A song belongs to a period if it was played so often in it.
const PAST_MIN_PLAYS: u32 = 2;

/// A song belongs to a part of the day if it was played so often in it.
const DAY_MIN_PLAYS: u32 = 2;

/// Other songs of an artist fit a part of the day if the artist was played so
/// often in it.
const DAY_MIN_ARTIST_PLAYS: u32 = 5;

/// A play a year ago says half as much about a member's day as one today.
const HALF_LIFE_SECONDS: f64 = 365.0 * 86_400.0;

/// How many plays at any time of day are added to a song's own before asking
/// when it is played: two plays, both in the morning, are no habit yet.
const DAY_DOUBT: f64 = 5.0;

const DAY_SECONDS: i64 = 86_400;

pub(crate) struct Candidate {
    pub(crate) song: u32,
    /// More than 0. Comparable only among those of the same `familiar`.
    pub(crate) score: f64,
    /// The member played the song itself for what the mix is about; for
    /// "Already here, never heard", they know its leading artist.
    pub(crate) familiar: bool,
    /// Familiar, but not among the songs the member plays most: for the
    /// families with quotas ([`crate::recipe::Recipe::quotas`]).
    pub(crate) neglected: bool,
    pub(crate) reason: Reason,
}

/// What a mix could be about, with its candidates.
pub(crate) struct Offer {
    pub(crate) about: About,
    pub(crate) candidates: Vec<Candidate>,
    /// The artist the mix is around: [`crate::recipe::Recipe::per_artist`]
    /// does not hold for them, a share of the mix does.
    pub(crate) lead: Option<u32>,
}

/// A family's offers at `now`, the preferred first.
pub(crate) fn offers(
    source: Source,
    history: &History<'_>,
    editions: Editions<'_>,
    now: i64,
) -> Vec<Offer> {
    let plays = history.until(now);
    let local = history.local(now);
    let mut offers = match source {
        Source::LatestPlays => latest(history.library, plays, now).into_iter().collect(),
        Source::PastPeriods => past_periods(history.library, plays, local.date(), editions.all()),
        Source::TimeOfDay => vec![time_of_day(history.library, plays, now, DayPart::of(local))],
        Source::Corner(slot) => corners::offer(history, slot, editions, now),
        Source::NeverHeard => never_heard::offer(history, now),
        Source::AroundArtist => around::offers(history, editions, now),
        Source::Occasion(occasion) => for_occasion::offer(history, occasion, now),
    };
    // Neither played, as far as that counts, nor new to the member.
    for offer in &mut offers {
        let candidates = &mut offer.candidates;
        candidates.retain(|candidate| candidate.familiar || !history.forgot(candidate.song));
    }
    offers
}

fn latest(library: &Library, plays: &[Heard], now: i64) -> Option<Offer> {
    let oldest = now.saturating_sub(REPEAT_MAX_AGE_SECONDS);
    let plays = &plays[plays.partition_point(|play| play.at < oldest)..];
    let mut size = REPEAT_FIRST_WINDOW;
    loop {
        let window = &plays[plays.len().saturating_sub(size)..];
        let candidates: Vec<Candidate> = counts(library, window)
            .filter(|(_, plays, _)| *plays >= REPEAT_MIN_PLAYS)
            .map(|(song, plays, since)| Candidate {
                song,
                score: f64::from(plays),
                familiar: true,
                neglected: false,
                reason: Reason::PlayedSince { since, plays },
            })
            .collect();
        if candidates.len() >= MAX_TRACKS || window.len() == plays.len() {
            let about = About::OnRepeat {
                since: window.first()?.at,
                plays: number(window.len()),
            };
            return Some(Offer {
                about,
                candidates,
                lead: None,
            });
        }
        size *= 2;
    }
}

/// The periods that are long over: first those never shown, then the one
/// shown longest ago. Months and years go round together, in an order that
/// looks like none, or a member would hear one year for three months.
fn past_periods<'e>(
    library: &Library,
    plays: &[Heard],
    today: NaiveDate,
    shown: impl Iterator<Item = &'e Edition>,
) -> Vec<Offer> {
    let mut last_shown: HashMap<Period, i64> = HashMap::new();
    for edition in shown {
        if let About::BackThen { period, .. } = &edition.about {
            let period = *period;
            let last = last_shown.entry(period).or_insert(edition.built_at);
            *last = edition.built_at.max(*last);
        }
    }
    let mut periods: HashMap<Period, Vec<Heard>> = HashMap::new();
    for play in plays {
        let (year, month) = (play.year, play.month);
        for period in [Period::Year(year), Period::Month { year, month }] {
            periods.entry(period).or_default().push(*play);
        }
    }
    let is_past = |period: Period| {
        let end = period.end();
        end.is_some_and(|end| today.signed_duration_since(end) >= PAST_MIN_AGE)
    };
    let mut periods: Vec<(Period, Vec<Heard>)> = periods
        .into_iter()
        .filter(|(period, _)| is_past(*period))
        .collect();
    // `None` comes before every time.
    periods.sort_by_key(|(period, _)| (last_shown.get(period).copied(), period.shuffled()));
    periods
        .into_iter()
        .map(|(period, plays)| Offer {
            about: About::BackThen {
                period,
                plays: number(plays.len()),
            },
            candidates: counts(library, &plays)
                .filter(|(_, plays, _)| *plays >= PAST_MIN_PLAYS)
                .map(|(song, plays, _)| Candidate {
                    song,
                    score: f64::from(plays),
                    familiar: true,
                    neglected: false,
                    reason: Reason::PlayedIn { period, plays },
                })
                .collect(),
            lead: None,
        })
        .collect()
}

impl Period {
    /// The first day after it.
    fn end(self) -> Option<NaiveDate> {
        let (year, month) = match self {
            Self::Month { year, month } if month < 12 => (year, month + 1),
            Self::Month { year, .. } | Self::Year(year) => (year.checked_add(1)?, 1),
        };
        NaiveDate::from_ymd_opt(year, month, 1)
    }

    /// Its place in an order without a pattern.
    fn shuffled(self) -> (u64, i32, u32) {
        let (year, month) = match self {
            Self::Year(year) => (year, 0),
            Self::Month { year, month } => (year, month),
        };
        let place = scramble(u64::from(month), u64::from(year.unsigned_abs()));
        (place, year, month)
    }
}

/// Songs heard in this part of the day, rated by how often and how much more
/// than at other times; and other songs by the artists heard in it, for
/// members of whom too few plays are known.
fn time_of_day(library: &Library, plays: &[Heard], now: i64, at: DayPart) -> Offer {
    #[derive(Clone, Default)]
    struct Tally {
        plays: u32,
        weight: f64,
        weight_all_day: f64,
    }
    let mut songs = vec![Tally::default(); library.song_count()];
    let mut artists = vec![Tally::default(); library.artist_count()];
    let mut all = Tally::default();
    for play in plays {
        // Whole seconds of a lifetime fit an f64.
        #[allow(clippy::cast_precision_loss)]
        let age = now.saturating_sub(play.at) as f64;
        let weight = (-age / HALF_LIFE_SECONDS).exp2();
        let leading = library.song(play.song).artists.first();
        let artist = leading.map(|artist| &mut artists[*artist as usize]);
        let tallies = [Some(&mut songs[play.song as usize]), artist, Some(&mut all)];
        for tally in tallies.into_iter().flatten() {
            tally.weight_all_day += weight;
            if play.part() == at.part {
                tally.weight += weight;
                tally.plays += 1;
            }
        }
    }
    // How much more it is played now than everything is.
    let usual = all.weight / all.weight_all_day.max(f64::MIN_POSITIVE);
    let score = |tally: &Tally| {
        let share = (tally.weight + DAY_DOUBT * usual) / (tally.weight_all_day + DAY_DOUBT);
        tally.weight * share / usual
    };
    let part = at.part;
    let candidates = library.songs().filter(|(_, song)| song.fits);
    let candidates = candidates.filter_map(|(index, song)| {
        let own = &songs[index as usize];
        if own.plays >= DAY_MIN_PLAYS {
            return Some(Candidate {
                song: index,
                score: score(own),
                familiar: true,
                neglected: false,
                reason: Reason::PlayedAt {
                    part,
                    plays: own.plays,
                },
            });
        }
        let artist = &artists[*song.artists.first()? as usize];
        (artist.plays >= DAY_MIN_ARTIST_PLAYS).then(|| Candidate {
            song: index,
            score: score(artist),
            familiar: false,
            neglected: false,
            reason: Reason::ArtistPlayedAt {
                part,
                plays: artist.plays,
            },
        })
    });
    Offer {
        lead: None,
        candidates: candidates.collect(),
        about: About::YourDay {
            weekday: at.weekday(),
            part,
            plays: all.plays,
        },
    }
}

/// Each song in `plays` that fits a mix, with its plays and the time of the
/// first one.
fn counts(library: &Library, plays: &[Heard]) -> impl Iterator<Item = (u32, u32, i64)> {
    let mut counts: BTreeMap<u32, (u32, i64)> = BTreeMap::new();
    for play in plays {
        counts.entry(play.song).or_insert((0, play.at)).0 += 1;
    }
    counts
        .into_iter()
        .filter(|(song, _)| library.song(*song).fits)
        .map(|(song, (plays, since))| (song, plays, since))
}

fn number(count: usize) -> u32 {
    u32::try_from(count).unwrap_or(u32::MAX)
}
