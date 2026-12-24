//! What a member said about artists, applied to the mix they have now.
//!
//! The tracks of an artist they want in no mix go at once, and the rest
//! stays as they know it: it is not filled up, and it is renewed when it
//! would have been. With too little left ([`starr_mix::MIN_LEFT`]), or
//! around that artist, another mix takes its place. If there is no other,
//! what is left stays; if nothing is, the mix is withdrawn: an empty
//! playlist is never written.
//!
//! Every run works this out from the editions as they were built and from
//! what the member says by now, not from what the last run did. So a run
//! that was interrupted is made up for by the next, and a statement taken
//! back gives back the mix as it was, until its time is up.

use serde_json::Value;
use starr_mix::{About, Left, MIN_TRACKS, Outcome, build_anew, left_of};

use super::{Change, Known, NewMix, Shortage, Version, Workshop, new_seed};

/// What is to change about the mix's current edition; `None` if nothing is.
pub(super) fn settle(
    workshop: &Workshop<'_>,
    mix: &Known,
) -> Result<Option<Change>, serde_json::Error> {
    let Some(current) = mix.current.and_then(|id| mix.version(id)) else {
        return Ok(None);
    };
    // The first one that is good enough, from the one that was there before
    // the member said anything.
    let replaced = replaced(workshop, mix, current);
    let mut left = replaced
        .iter()
        .rev()
        .map(|version| (*version, left_of(workshop.library, &version.edition)));
    if let Some((version, left)) = left.find(|(_, left)| left.is_enough()) {
        return to(mix, current, version, &left);
    }

    let as_built = mix.as_built(current);
    let seed = new_seed();
    let outcome = workshop.with_editions(mix, |editions| {
        let history = workshop.history;
        build_anew(history, mix.family, editions, workshop.now, seed)
    });
    let left = left_of(workshop.library, &as_built.edition);
    Ok(Some(match outcome {
        Outcome::Build(built) => {
            let new = NewMix::of(&built, seed, workshop.library)?;
            Change::Instead(as_built.stored.id, new)
        }
        Outcome::Leave(_) | Outcome::Withdraw(_) if left.is_better_than_none() => {
            return to(mix, current, as_built, &left);
        }
        // Nothing changed since it was emptied.
        _ if mix.emptied => return Ok(None),
        Outcome::Withdraw(why) => Change::Emptied(current.stored.id, why.into()),
        Outcome::Leave(_) => Change::Emptied(
            current.stored.id,
            Shortage::Tracks {
                found: 0,
                needed: MIN_TRACKS,
                no_lead: None,
            },
        ),
    }))
}

/// The current edition as it was built, and those it replaced whose time is
/// not up, the latest first.
fn replaced<'a>(workshop: &Workshop<'_>, mix: &'a Known, current: &'a Version) -> Vec<&'a Version> {
    let mut version = mix.as_built(current);
    let mut replaced = vec![version];
    while let Some(before) = version.stored.replaces.and_then(|id| mix.version(id)) {
        let before = mix.as_built(before);
        let renewed = mix
            .family
            .renewed_at(workshop.zone, before.edition.built_at);
        // Each replaced an earlier one, so this ends.
        if renewed <= workshop.now || before.stored.id >= version.stored.id {
            break;
        }
        replaced.push(before);
        version = before;
    }
    replaced
}

/// From the current edition to what is left of another, or of itself.
fn to(
    mix: &Known,
    current: &Version,
    version: &Version,
    left: &Left,
) -> Result<Option<Change>, serde_json::Error> {
    let again = |id| (mix.emptied || current.stored.id != id).then_some(Change::Restored(id));
    if left.is_whole() {
        return Ok(again(version.stored.id));
    }
    // Shortened like this before.
    let same = mix.versions.iter().find(|known| {
        known.stored.shortened
            && known.stored.replaces == Some(version.stored.id)
            && known.edition == left.edition
    });
    if let Some(same) = same {
        return Ok(again(same.stored.id));
    }
    Ok(Some(Change::Shortened {
        replaces: version.stored.id,
        about: about(&left.edition.about)?,
        tracks: without_the_others(&version.stored.tracks, &left.edition.tracks)?,
    }))
}

fn about(about: &About) -> Result<String, serde_json::Error> {
    serde_json::to_string(about)
}

/// The stored tracks that are left, each with all that is stored of it.
fn without_the_others(stored: &str, left: &[i64]) -> Result<String, serde_json::Error> {
    let mut picks: Vec<Value> = serde_json::from_str(stored)?;
    picks.retain(|pick| pick["track"].as_i64().is_some_and(|id| left.contains(&id)));
    serde_json::to_string(&picks)
}
