//! From candidates to a mix, the same way for every family.

use std::collections::{HashMap, HashSet};

use crate::candidates::{Candidate, offers};
use crate::history::{DayPart, History, MIN_ARTISTS, MIN_PLAYS, week};
use crate::library::Library;
use crate::order::{Placed, arrange};
use crate::recipe::{Family, MAX_TRACKS, MIN_TRACKS, Recipe, Renewal};
use crate::seed::{fraction, scramble};
use crate::title::{About, Reason};

/// At most one in so many tracks of a mix made several times a day was in
/// the edition before; the same goes for yesterday's edition for this part of
/// the day, unless there would be no mix then.
const ONE_REPEATED_IN: usize = 3;

/// Editions older than this are no longer "yesterday's": a part of the day
/// begins again after 24 hours and lasts up to 7.
const YESTERDAY_SECONDS: i64 = 36 * 3600;

/// A mix made several times a day stays for so long if too few tracks fit.
/// Whoever listens only in the evening and knows few songs gets a new one
/// every other day, and the playlist is not to come and go in between.
const KEPT_SECONDS: i64 = 3 * 24 * 3600;

/// Chance chooses among so many of the best: enough for a full mix beside two
/// earlier ones of which it may repeat only a third, and few enough that it
/// stays with what fits well.
const DRAWN_FROM: usize = 3 * MAX_TRACKS;

/// At most one in so many tracks is not familiar, so that a mix stays the
/// member's own.
const ONE_UNFAMILIAR_IN: usize = 2;

/// A mix as it was built earlier.
#[derive(Clone, PartialEq, Eq)]
pub struct Edition {
    /// Unix seconds.
    pub built_at: i64,
    pub about: About,
    pub tracks: Vec<i64>,
}

/// The earlier editions of a member's mix.
#[derive(Debug, Clone, Copy, Default)]
pub struct Editions<'a> {
    /// The one in the member's music app; `None` before the first and after a
    /// withdrawal.
    pub current: Option<&'a Edition>,
    /// Those before it, in any order. "Your day" needs the last two days,
    /// "Back then" all of them to go through every period before one comes
    /// again.
    pub earlier: &'a [Edition],
}

impl<'a> Editions<'a> {
    fn all(self) -> impl Iterator<Item = &'a Edition> {
        self.earlier.iter().chain(self.current)
    }
}

/// What is to happen with a mix.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    Build(Mix),
    /// The current edition stays as it is.
    Leave(Kept),
    /// There is to be no such mix; an earlier edition goes.
    Withdraw(Withdrawn),
}

/// Why an edition stays.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kept {
    /// The next one is not due yet.
    Current,
    /// A new one would be much the same as the current one. So who plays the
    /// same few songs all day sees the title of an earlier part of the day,
    /// for a day and a half at most.
    NothingNew,
    /// Too few tracks fit this part of the day. Another one may do better:
    /// who never listens at night keeps the evening's mix until morning.
    TooFewTracks { found: usize, needed: usize },
}

/// Why there is no mix.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Withdrawn {
    /// Fewer plays than [`MIN_PLAYS`] or artists than [`MIN_ARTISTS`] among
    /// the tracks in the library.
    TooLittleHeard { plays: usize, artists: usize },
    /// Too few tracks fit.
    TooFewTracks { found: usize, needed: usize },
}

/// A new edition.
#[derive(Clone, PartialEq, Eq)]
pub struct Mix {
    pub about: About,
    /// In the order to play them; never fewer than [`MIN_TRACKS`].
    pub tracks: Vec<Pick>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Pick {
    pub track: i64,
    pub reason: Reason,
}

/// Names no track: what a member listens to stays out of logs.
impl std::fmt::Debug for Edition {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Edition({} tracks)", self.tracks.len())
    }
}

/// Names no track, like [`Edition`].
impl std::fmt::Debug for Mix {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Mix({:?}, {} tracks)", self.about, self.tracks.len())
    }
}

/// Names no track, like [`Edition`].
impl std::fmt::Debug for Pick {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Pick({:?})", self.reason)
    }
}

/// The member's mix of `family` at `now` (Unix seconds).
#[must_use]
pub fn build(
    history: &History<'_>,
    family: Family,
    editions: Editions<'_>,
    now: i64,
    seed: u64,
) -> Outcome {
    let library = history.library;
    if let Some(too_little) = too_little_heard(history, now) {
        return Outcome::Withdraw(too_little);
    }
    let recipe = family.recipe();
    let current = editions.current;
    if current.is_some_and(|current| !is_due(recipe.renewal, history, current.built_at, now)) {
        return Outcome::Leave(Kept::Current);
    }

    let avoided = match recipe.renewal {
        Renewal::Weekly => Avoided {
            editions: Vec::new(),
            firm: 0,
        },
        Renewal::PartOfDay => avoided(history, editions, now),
    };
    let same_period = |about: About| match (about, current.map(|current| current.about)) {
        (About::BackThen { period, .. }, Some(About::BackThen { period: last, .. })) => {
            period == last
        }
        _ => false,
    };
    let mut found = 0;
    let mut nothing_new = false;
    for offer in offers(&recipe.source, history, editions.all(), now) {
        let mut ranked = rank(offer.candidates, recipe.drawn, library, seed);
        let unlimited = choose(&ranked, &recipe, library, &[]);
        if let Err(enough_for) = unlimited {
            found = found.max(enough_for);
            continue;
        }
        if same_period(offer.about) {
            nothing_new = true;
            continue;
        }
        let mut limited = avoided.editions.as_slice();
        if choose(&ranked, &recipe, library, limited).is_err() {
            let (firm, yielding) = limited.split_at(avoided.firm);
            limited = firm;
            // What is new comes first then.
            ranked.sort_by_key(|c| yielding.iter().any(|songs| songs.contains(&c.song)));
        }
        if let Ok(chosen) = choose(&ranked, &recipe, library, limited) {
            return Outcome::Build(Mix {
                about: offer.about,
                tracks: in_order(&chosen, library),
            });
        }
        nothing_new = true;
    }

    let needed = MIN_TRACKS;
    let recent = current.is_some_and(|current| is_within(KEPT_SECONDS, current, now));
    if nothing_new {
        Outcome::Leave(Kept::NothingNew)
    } else if recipe.renewal == Renewal::PartOfDay && recent {
        Outcome::Leave(Kept::TooFewTracks { found, needed })
    } else {
        Outcome::Withdraw(Withdrawn::TooFewTracks { found, needed })
    }
}

fn too_little_heard(history: &History<'_>, now: i64) -> Option<Withdrawn> {
    let plays = history.until(now);
    let leading = |song| history.library.song(song).artists.first();
    let artists: HashSet<u32> = plays
        .iter()
        .filter_map(|play| leading(play.song).copied())
        .collect();
    let (plays, artists) = (plays.len(), artists.len());
    (plays < MIN_PLAYS || artists < MIN_ARTISTS)
        .then_some(Withdrawn::TooLittleHeard { plays, artists })
}

fn is_due(renewal: Renewal, history: &History<'_>, built_at: i64, now: i64) -> bool {
    let (then, now) = (history.local(built_at), history.local(now));
    match renewal {
        Renewal::Weekly => week(then.date()) != week(now.date()),
        Renewal::PartOfDay => DayPart::of(then) != DayPart::of(now),
    }
}

fn is_within(seconds: i64, edition: &Edition, now: i64) -> bool {
    now.saturating_sub(edition.built_at) <= seconds
}

/// What an edition made several times a day must differ from.
struct Avoided {
    /// The songs in the member's app now and, if it is another edition, those
    /// of yesterday's for this part of the day.
    editions: Vec<HashSet<u32>>,
    /// How many of them keep their limit even if there is no new edition
    /// then: the current one does. Of yesterday's as many songs as needed may
    /// come again: that is better than none for this part of the day.
    firm: usize,
}

fn avoided(history: &History<'_>, editions: Editions<'_>, now: i64) -> Avoided {
    let part = |at| DayPart::of(history.local(at)).part;
    let recent = |edition: &&Edition| is_within(YESTERDAY_SECONDS, edition, now);
    let songs = |edition: &Edition| -> HashSet<u32> {
        let tracks = edition.tracks.iter();
        tracks
            .filter_map(|track| history.library.song_of(*track))
            .collect()
    };
    let current = editions.current.filter(recent).map(songs);
    let same_part = editions
        .all()
        .filter(recent)
        .filter(|edition| part(edition.built_at) == part(now))
        .max_by_key(|edition| edition.built_at)
        .map(songs);
    Avoided {
        firm: usize::from(current.is_some()),
        editions: current.into_iter().chain(same_part).collect(),
    }
}

/// From the first to take to the last: familiar songs before others, then by
/// score, equals by chance.
fn rank(
    mut candidates: Vec<Candidate>,
    drawn: bool,
    library: &Library,
    seed: u64,
) -> Vec<Candidate> {
    let chance =
        |candidate: &Candidate| scramble(seed, library.song(candidate.song).track.cast_unsigned());
    candidates.sort_by(|a, b| {
        b.familiar
            .cmp(&a.familiar)
            .then(b.score.total_cmp(&a.score))
            .then_with(|| chance(a).cmp(&chance(b)))
            .then(a.song.cmp(&b.song))
    });
    if drawn {
        for kind in candidates.chunk_by_mut(|a, b| a.familiar == b.familiar) {
            let best = kind.len().min(DRAWN_FROM);
            // A draw without putting back, in which twice the score is twice
            // the chance to be next.
            // Another chance than above, or equals at the cut would be the
            // unlucky ones here.
            let luck = |candidate: &Candidate| fraction(scramble(!seed, chance(candidate)));
            let key = |candidate: &Candidate| -luck(candidate).ln() / candidate.score;
            kind[..best].sort_by(|a, b| key(a).total_cmp(&key(b)).then(a.song.cmp(&b.song)));
        }
    }
    candidates
}

/// As many of the candidates as keep to the quotas, up to [`MAX_TRACKS`]; or
/// how many there were if that is less than [`MIN_TRACKS`].
fn choose<'a>(
    ranked: &'a [Candidate],
    recipe: &Recipe,
    library: &Library,
    earlier: &[HashSet<u32>],
) -> Result<Vec<&'a Candidate>, usize> {
    // Some quotas are shares of the length. So if it cannot be reached, they
    // shrink with it.
    let mut length = MAX_TRACKS;
    loop {
        let chosen = choose_of(length, ranked, recipe, library, earlier);
        if chosen.len() < MIN_TRACKS {
            return Err(chosen.len());
        }
        if chosen.len() == length {
            return Ok(chosen);
        }
        length = chosen.len();
    }
}

fn choose_of<'a>(
    length: usize,
    ranked: &'a [Candidate],
    recipe: &Recipe,
    library: &Library,
    earlier: &[HashSet<u32>],
) -> Vec<&'a Candidate> {
    let mut chosen = Vec::with_capacity(length);
    let mut of_artist: HashMap<u32, usize> = HashMap::new();
    let mut unfamiliar_left = length / ONE_UNFAMILIAR_IN;
    let mut repeats_left = vec![length / ONE_REPEATED_IN; earlier.len()];
    for candidate in ranked {
        if chosen.len() == length {
            break;
        }
        let artists = &library.song(candidate.song).artists;
        let taken = |artist| of_artist.get(artist).copied().unwrap_or(0);
        let full = |most| artists.iter().any(|artist| taken(artist) >= most);
        let repeats = |songs: &HashSet<u32>| songs.contains(&candidate.song);
        if recipe.per_artist.is_some_and(full)
            || (!candidate.familiar && unfamiliar_left == 0)
            || earlier
                .iter()
                .zip(&repeats_left)
                .any(|(e, left)| *left == 0 && repeats(e))
        {
            continue;
        }
        for artist in artists {
            *of_artist.entry(*artist).or_default() += 1;
        }
        if !candidate.familiar {
            unfamiliar_left -= 1;
        }
        for (edition, left) in earlier.iter().zip(&mut repeats_left) {
            *left -= usize::from(repeats(edition));
        }
        chosen.push(candidate);
    }
    chosen
}

fn in_order(chosen: &[&Candidate], library: &Library) -> Vec<Pick> {
    let placed: Vec<Placed<'_>> = chosen
        .iter()
        .map(|candidate| Placed {
            artists: &library.song(candidate.song).artists,
            familiar: candidate.familiar,
        })
        .collect();
    let pick = |i: usize| Pick {
        track: library.song(chosen[i].song).track,
        reason: chosen[i].reason,
    };
    arrange(&placed).into_iter().map(pick).collect()
}
