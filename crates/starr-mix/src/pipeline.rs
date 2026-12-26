//! From candidates to a mix, the same way for every family.

use std::collections::{HashMap, HashSet};

use crate::around::{CENTRE_IN, NoLead, no_lead};
use crate::candidates::{Candidate, offers};
use crate::corners::SHARES;
use crate::history::{DayPart, History, MIN_ARTISTS, MIN_PLAYS};
use crate::library::Library;
use crate::occasions::TooLittleMeasured;
use crate::order::{Placed, arrange, by_sound};
use crate::recipe::{Family, MAX_TRACKS, MIN_TRACKS, Recipe, Renewal, Slot, Source};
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
/// every other day, and the playlist is not to come and go in between. A
/// corner of "Your mixes" missing for a day or two keeps its playlist too.
pub(crate) const KEPT_SECONDS: i64 = 3 * 24 * 3600;

/// A mix for an occasion stays for so long if too little of the library is
/// measured or too few tracks fit: many new albums at once, or another sound
/// model, take some nights to measure, and what fit still does.
const OCCASION_KEPT_SECONDS: i64 = 28 * 24 * 3600;

/// Chance chooses among so many of the best: enough for a full mix beside two
/// earlier ones of which it may repeat only a third, and few enough that it
/// stays with what fits well.
const DRAWN_FROM: usize = 3 * MAX_TRACKS;

/// At most one in so many tracks is not familiar, so that a mix stays the
/// member's own.
const ONE_UNFAMILIAR_IN: usize = 2;

/// So many familiar tracks are left for the next edition where others can
/// take their place: with a third of this one, half of a full mix.
const HELD_BACK: usize = MAX_TRACKS.div_ceil(ONE_UNFAMILIAR_IN) - MAX_TRACKS / ONE_REPEATED_IN;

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
    /// The current editions of the family's other mixes, in any order:
    /// "Your mixes" share the member's corners out between them. The mix's
    /// own may be among them.
    pub beside: &'a [Edition],
    /// The family's slots the member let go. Each keeps the corner its last
    /// edition among `beside` holds: that corner comes back in no other
    /// slot, and the slot takes no other corner.
    pub closed: &'a [Slot],
}

impl<'a> Editions<'a> {
    pub(crate) fn all(self) -> impl Iterator<Item = &'a Edition> {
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
    /// who never listens at night keeps the evening's mix until morning. And
    /// a mix for an occasion does not go for a song too few.
    TooFewTracks { found: usize, needed: usize },
    /// Too few of the library's songs are measured at the moment.
    TooLittleMeasured(TooLittleMeasured),
}

/// Why there is no mix.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Withdrawn {
    /// Fewer plays than [`MIN_PLAYS`] or artists than [`MIN_ARTISTS`] among
    /// the tracks in the library.
    TooLittleHeard { plays: usize, artists: usize },
    /// Too few tracks fit.
    TooFewTracks { found: usize, needed: usize },
    /// No artist can lead "Around an artist".
    NoLead(NoLead),
    /// Too few of the library's songs are measured for a mix for an occasion.
    TooLittleMeasured(TooLittleMeasured),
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
    /// The member knows it. The others are spread among these.
    pub(crate) familiar: bool,
}

impl Mix {
    /// Let tracks that sound alike follow each other more often. The tracks
    /// stay the same, and so does what their order is for otherwise.
    ///
    /// `library` is the one the mix was built from; `sounds` says how its
    /// tracks sound to one and the same model. A track that is not in there
    /// keeps its place. Not a part of [`build`], because only now is it known
    /// which of the library's sounds are needed.
    pub fn order_by_sound(&mut self, library: &Library, sounds: &HashMap<i64, Vec<f32>>) {
        let placed: Vec<Placed<'_>> = self
            .tracks
            .iter()
            .map(|pick| Placed {
                artists: library
                    .song_of(pick.track)
                    .map_or(&[], |song| &library.song(song).artists),
                familiar: pick.familiar,
            })
            .collect();
        let of_track = |pick: &Pick| sounds.get(&pick.track).map(Vec::as_slice);
        let sounds: Vec<Option<&[f32]>> = self.tracks.iter().map(of_track).collect();
        let order = by_sound(&placed, &sounds);
        self.tracks = order.into_iter().map(|i| self.tracks[i]).collect();
    }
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
    make(history, family, editions, now, seed, false)
}

/// [`build`], though the current edition is not due yet: the member said
/// something that leaves too little of it ([`crate::left_of`]). Its other
/// rules hold: "Your mixes" keep their corner, and the time or the artist a
/// mix was about does not come again.
#[must_use]
pub fn build_anew(
    history: &History<'_>,
    family: Family,
    editions: Editions<'_>,
    now: i64,
    seed: u64,
) -> Outcome {
    make(history, family, editions, now, seed, true)
}

fn make(
    history: &History<'_>,
    family: Family,
    editions: Editions<'_>,
    now: i64,
    seed: u64,
    anew: bool,
) -> Outcome {
    let library = history.library;
    if let Some(too_little) = too_little_heard(history, now) {
        return Outcome::Withdraw(too_little);
    }
    let recipe = family.recipe();
    let current = editions.current;
    if !anew
        && current
            .is_some_and(|current| !recipe.renewal.is_due(history.zone, current.built_at, now))
    {
        return Outcome::Leave(Kept::Current);
    }

    let is_occasion = matches!(recipe.source, Source::Occasion(_));
    let kept_for = match recipe.renewal {
        _ if is_occasion => Some(OCCASION_KEPT_SECONDS),
        Renewal::PartOfDay | Renewal::Daily => Some(KEPT_SECONDS),
        Renewal::Weekly => None,
    };
    let stays = kept_for
        .zip(current)
        .is_some_and(|(seconds, current)| is_within(seconds, current, now));
    if let (true, Err(why)) = (is_occasion, &library.occasions) {
        return if stays {
            Outcome::Leave(Kept::TooLittleMeasured(*why))
        } else {
            Outcome::Withdraw(Withdrawn::TooLittleMeasured(*why))
        };
    }

    let avoided = match recipe.renewal {
        Renewal::PartOfDay => avoided(history, editions, now),
        _ if recipe.fresh => Avoided {
            editions: current
                .map(|current| songs(history, current))
                .into_iter()
                .collect(),
            firm: usize::from(current.is_some()),
        },
        _ => Avoided {
            editions: Vec::new(),
            firm: 0,
        },
    };
    let same_period = |about: &About| match (about, current.map(|current| &current.about)) {
        (About::BackThen { period, .. }, Some(About::BackThen { period: last, .. })) => {
            period == last
        }
        _ => false,
    };
    let mut found = 0;
    let mut nothing_new = false;
    let offers = offers(recipe.source, history, editions, now);
    if family == Family::AroundArtist && offers.is_empty() {
        return Outcome::Withdraw(Withdrawn::NoLead(no_lead(history, now)));
    }
    for offer in offers {
        let lead = offer.lead;
        let mut ranked = rank(offer.candidates, &recipe, library, seed);
        if recipe.fresh && !recipe.quotas {
            hold_back(&mut ranked, &recipe, library, lead);
        }
        let unlimited = choose(&ranked, &recipe, library, lead, &[]);
        if let Err(enough_for) = unlimited {
            found = found.max(enough_for);
            continue;
        }
        if same_period(&offer.about) {
            nothing_new = true;
            continue;
        }
        let mut limited = avoided.editions.as_slice();
        if choose(&ranked, &recipe, library, lead, limited).is_err() {
            let (firm, yielding) = limited.split_at(avoided.firm);
            limited = firm;
            // What is new comes first then.
            ranked.sort_by_key(|c| yielding.iter().any(|songs| songs.contains(&c.song)));
        }
        let chosen = match choose(&ranked, &recipe, library, lead, limited) {
            Ok(chosen) => Some(chosen),
            Err(_) if recipe.fresh => fewest_again(&mut ranked, &recipe, library, lead, &avoided),
            Err(_) => None,
        };
        if let Some(chosen) = chosen {
            return Outcome::Build(Mix {
                about: offer.about.clone(),
                tracks: in_order(&chosen, library),
            });
        }
        nothing_new = true;
    }

    let needed = MIN_TRACKS;
    if nothing_new {
        Outcome::Leave(Kept::NothingNew)
    } else if stays {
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
    let songs = |edition: &Edition| songs(history, edition);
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

/// A mix that may repeat only a third of the one before, whose candidates
/// are too few for that: as short as a mix may be, with few songs of the
/// current edition, as the per-artist limit allows: songs the member knows first,
/// then unknown ones up to their usual share, then the rest. The first may
/// only be shorter than the current edition, so that the next can change.
/// `None` if it would be the current edition again.
fn fewest_again<'a>(
    ranked: &'a mut [Candidate],
    recipe: &Recipe,
    library: &Library,
    lead: Option<u32>,
    avoided: &Avoided,
) -> Option<Vec<&'a Candidate>> {
    let again = |c: &Candidate| avoided.editions.iter().any(|songs| songs.contains(&c.song));
    let mut unknown_left = if recipe.quotas {
        quotas(MIN_TRACKS)[2]
    } else {
        MIN_TRACKS / ONE_UNFAMILIAR_IN
    };
    let order: HashMap<u32, u8> = ranked
        .iter()
        .map(|c| {
            let place = match (again(c), c.familiar) {
                (false, true) => 0,
                (false, false) if unknown_left > 0 => {
                    unknown_left -= 1;
                    0
                }
                (true, true) => 1,
                (false, false) => 2,
                (true, false) => 3,
            };
            (c.song, place)
        })
        .collect();
    ranked.sort_by_key(|c| order.get(&c.song).copied().unwrap_or(u8::MAX));
    let recipe = Recipe {
        quotas: false,
        ..*recipe
    };
    let chosen = choose_of(MIN_TRACKS, ranked, &recipe, library, lead, &[]);
    let songs: HashSet<u32> = chosen.iter().map(|c| c.song).collect();
    let same = avoided.editions.contains(&songs);
    (chosen.len() == MIN_TRACKS && !same).then_some(chosen)
}

/// The songs of an edition that are in the library.
fn songs(history: &History<'_>, edition: &Edition) -> HashSet<u32> {
    let tracks = edition.tracks.iter();
    tracks
        .filter_map(|track| history.library.song_of(*track))
        .collect()
}

/// Which share of [`SHARES`] a candidate is in: loved, neglected, new.
const fn kind(candidate: &Candidate) -> usize {
    match (candidate.familiar, candidate.neglected) {
        (true, false) => 0,
        (true, true) => 1,
        (false, _) => 2,
    }
}

/// From the first to take to the last: familiar songs before others (with
/// quotas, each kind in its share), then by score, equals by chance.
fn rank(
    mut candidates: Vec<Candidate>,
    recipe: &Recipe,
    library: &Library,
    seed: u64,
) -> Vec<Candidate> {
    let chance =
        |candidate: &Candidate| scramble(seed, library.song(candidate.song).track.cast_unsigned());
    candidates.sort_by(|a, b| {
        kind(a)
            .cmp(&kind(b))
            .then(b.score.total_cmp(&a.score))
            .then_with(|| chance(a).cmp(&chance(b)))
            .then(a.song.cmp(&b.song))
    });
    if recipe.drawn {
        for kind in candidates.chunk_by_mut(|a, b| self::kind(a) == self::kind(b)) {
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
    if recipe.quotas {
        // Each kind as evenly through the ranking as its share asks: the
        // n-th of a kind comes at (n + 1/2) / share.
        let mut so_far = [0_u32; 3];
        let mut placed: Vec<(f64, Candidate)> = candidates
            .into_iter()
            .map(|candidate| {
                let kind = kind(&candidate);
                let place = (f64::from(so_far[kind]) + 0.5) / SHARES[kind];
                so_far[kind] += 1;
                (place, candidate)
            })
            .collect();
        placed.sort_by(|a, b| a.0.total_cmp(&b.0).then(kind(&a.1).cmp(&kind(&b.1))));
        candidates = placed.into_iter().map(|(_, candidate)| candidate).collect();
    }
    candidates
}

/// Move the last familiar songs behind the others: a member who knows few that
/// fit would have them all in one edition, and too few again for the next,
/// which may repeat only a third. Not if the mix got shorter, where new songs
/// by the same artists would take their places.
fn hold_back(ranked: &mut [Candidate], recipe: &Recipe, library: &Library, lead: Option<u32>) {
    let length = |ranked: &[Candidate]| match choose(ranked, recipe, library, lead, &[]) {
        Ok(chosen) => chosen.len(),
        Err(found) => found,
    };
    let familiar = ranked.partition_point(|candidate| candidate.familiar);
    let held = familiar.min(HELD_BACK);
    let before = length(ranked);
    ranked[familiar - held..].rotate_left(held);
    if length(ranked) < before {
        ranked[familiar - held..].rotate_right(held);
    }
}

/// As many of the candidates as keep to the quotas, up to [`MAX_TRACKS`]; or
/// how many there were if that is less than [`MIN_TRACKS`].
fn choose<'a>(
    ranked: &'a [Candidate],
    recipe: &Recipe,
    library: &Library,
    lead: Option<u32>,
    earlier: &[HashSet<u32>],
) -> Result<Vec<&'a Candidate>, usize> {
    // Some quotas are shares of the length. So if it cannot be reached, they
    // shrink with it.
    let mut length = MAX_TRACKS;
    loop {
        let chosen = choose_of(length, ranked, recipe, library, lead, earlier);
        if chosen.len() < MIN_TRACKS {
            return Err(chosen.len());
        }
        if chosen.len() == length {
            return Ok(chosen);
        }
        length = chosen.len();
    }
}

/// `lead` is the artist the mix is around: of them, a share of `length`
/// rather than [`Recipe::per_artist`].
fn choose_of<'a>(
    length: usize,
    ranked: &'a [Candidate],
    recipe: &Recipe,
    library: &Library,
    lead: Option<u32>,
    earlier: &[HashSet<u32>],
) -> Vec<&'a Candidate> {
    let mut taken = vec![false; ranked.len()];
    let mut count = 0;
    let mut of_artist: HashMap<u32, usize> = HashMap::new();
    let mut unfamiliar_left = length / ONE_UNFAMILIAR_IN;
    let mut repeats_left = vec![length / ONE_REPEATED_IN; earlier.len()];
    // With quotas, each kind first up to its share; where a kind has too
    // few, familiar songs fill up, and only then others.
    let mut kinds_left = recipe.quotas.then(|| quotas(length));
    let mut familiar_only = recipe.quotas;
    loop {
        for (n, candidate) in ranked.iter().enumerate() {
            if count == length {
                break;
            }
            let artists = &library.song(candidate.song).artists;
            let taken_of = |artist| of_artist.get(artist).copied().unwrap_or(0);
            let full = |most| {
                artists.iter().any(|artist| {
                    let most = if lead == Some(*artist) {
                        length / CENTRE_IN
                    } else {
                        most
                    };
                    taken_of(artist) >= most
                })
            };
            let repeats = |songs: &HashSet<u32>| songs.contains(&candidate.song);
            if taken[n]
                || kinds_left.is_some_and(|left| left[kind(candidate)] == 0)
                || (familiar_only && kinds_left.is_none() && !candidate.familiar)
                || recipe.per_artist.is_some_and(full)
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
            if let Some(left) = &mut kinds_left {
                left[kind(candidate)] -= 1;
            }
            taken[n] = true;
            count += 1;
        }
        if count == length {
            break;
        }
        if kinds_left.take().is_none() {
            if !familiar_only {
                break;
            }
            familiar_only = false;
        }
    }
    // In the order of the ranking, which the order of play starts from.
    ranked
        .iter()
        .zip(taken)
        .filter_map(|(candidate, taken)| taken.then_some(candidate))
        .collect()
}

/// How many of each kind a mix of `length` holds: loved, neglected, new.
fn quotas(length: usize) -> [usize; 3] {
    #[allow(
        clippy::cast_precision_loss,
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss
    )] // shares of at most 40
    let share = |kind: usize| (length as f64 * SHARES[kind]).round() as usize;
    let loved = share(0);
    let neglected = share(1).min(length - loved);
    [loved, neglected, length - loved - neglected]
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
        familiar: chosen[i].familiar,
    };
    arrange(&placed).into_iter().map(pick).collect()
}

#[cfg(test)]
mod tests {
    use super::quotas;

    #[test]
    fn quotas_are_shares_of_the_length() {
        assert_eq!(quotas(40), [24, 10, 6]);
        assert_eq!(quotas(30), [18, 8, 4]);
        assert_eq!(quotas(20), [12, 5, 3]);
        assert_eq!(quotas(1), [1, 0, 0]);
    }
}
