//! Mixes for an occasion: to wind down, for a party, for sport.
//!
//! First comes whether a song goes with the occasion by its sound
//! ([`crate::Occasions`]), the same for every member. Only of those that do,
//! what the member plays decides:
//!
//! - songs they played, the more the better, but on a root so that a few
//!   favourites do not take over;
//! - to fill up, songs they never played that "Already here, never heard"
//!   would offer them too, above all those by an artist they play.
//!
//! Either way, the best fit counts for twice the last one that still fits. A
//! song the member only skipped is neither.

use std::collections::HashMap;

use crate::candidates::{Candidate, Offer};
use crate::history::History;
use crate::never_heard::unheard;
use crate::occasions::Occasion;
use crate::title::{About, Reason};

/// The offer of an occasion; none while too few songs are measured.
pub(crate) fn offer(history: &History<'_>, occasion: Occasion, now: i64) -> Vec<Offer> {
    let library = history.library;
    let Ok(occasions) = &library.occasions else {
        return Vec::new();
    };
    // How well each song that fits does, from a half to 1.
    let fits: HashMap<u32, f64> = occasions
        .fitting(occasion)
        .iter()
        .filter_map(|fit| Some((library.song_of(fit.track)?, f64::midpoint(1.0, fit.place()))))
        .filter(|(song, _)| library.song(*song).fits)
        .collect();
    let taste = history.taste(now);
    let played = fits.iter().filter_map(|(song, fit)| {
        let own = taste.songs[*song as usize];
        (own.plays > 0).then(|| Candidate {
            song: *song,
            score: (own.weight.sqrt() * fit).max(f64::MIN_POSITIVE),
            familiar: true,
            neglected: false,
            reason: Reason::PlayedLast {
                plays: own.plays,
                last: own.last,
            },
        })
    });
    let new = unheard(history, now).1.into_iter().filter_map(|candidate| {
        let fit = fits.get(&candidate.song)?;
        // Any artist they play before all others.
        let known = if candidate.familiar { 1.0 } else { 0.0 };
        Some(Candidate {
            score: (known + candidate.score) * fit,
            familiar: false,
            neglected: false,
            ..candidate
        })
    });
    vec![Offer {
        about: About::Occasion {
            occasion,
            songs: u32::try_from(fits.len()).unwrap_or(u32::MAX),
        },
        candidates: played.chain(new).collect(),
        lead: None,
    }]
}
