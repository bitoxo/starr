//! What Starr says about an album, as the types of `starr-sort`.

use starr_sort::album as sort;

use super::client::{Credit, Details, Edition, Medium};

/// More discs than any album has; the number of one is not to be trusted
/// with memory.
const MAX_DISCS: u32 = 500;

/// `None` if there is nothing to compare files with.
pub fn album(details: &Details) -> Option<sort::Album> {
    let order = &details.order;
    let mut complete = details.editions_complete;
    let mut editions = Vec::new();
    for known in &details.editions {
        match edition(known) {
            Some(edition) => editions.push(edition),
            // One of videos only is no loss.
            None => complete &= !known.media.iter().any(has_audio),
        }
    }
    if editions.is_empty() || details.artists.is_empty() {
        return None;
    }
    let types = order.primary_type.iter().chain(&order.secondary_types);
    Some(sort::Album {
        id: order.release_group?,
        title: order.title.clone(),
        artists: credits(&details.artists),
        types: types.map(|kind| spelled(kind)).collect(),
        first_release: order.release_date.as_deref().and_then(|date| {
            let known = match order.release_date_precision.as_deref() {
                Some("year") => date.get(..4),
                Some("month") => date.get(..7),
                _ => Some(date),
            };
            known?.parse().ok()
        }),
        editions,
        complete,
    })
}

/// A type as `MusicBrainz` spells it.
fn spelled(kind: &str) -> String {
    match kind {
        "ep" => "EP".to_owned(),
        "dj_mix" => "DJ-mix".to_owned(),
        "mixtape" => "Mixtape/Street".to_owned(),
        _ => {
            let mut letters = kind.chars();
            let first = letters.next().into_iter().flat_map(char::to_uppercase);
            first.chain(letters).collect::<String>().replace('_', " ")
        }
    }
}

fn credits(credits: &[Credit]) -> Vec<sort::Credit> {
    credits
        .iter()
        .map(|credit| sort::Credit {
            id: credit.id,
            name: credit.name.clone(),
            join: credit.join.clone(),
        })
        .collect()
}

/// `None` without audio, or if a track has no recording: its ID would be
/// missing in the files.
fn edition(edition: &Edition) -> Option<sort::Edition> {
    let mut discs: Vec<Vec<sort::Track>> = Vec::new();
    for medium in edition.media.iter().filter(|medium| has_audio(medium)) {
        if !(1..=MAX_DISCS).contains(&medium.position) {
            return None;
        }
        let at = usize::try_from(medium.position).ok()?;
        // A DVD before a CD leaves its place empty: the CD is still disc 2.
        if discs.len() < at {
            discs.resize_with(at, Vec::new);
        }
        for track in &medium.tracks {
            discs[at - 1].push(sort::Track {
                id: track.id,
                recording: track.recording?,
                position: track.position,
                title: track.title.clone(),
                length_ms: track.length_ms,
                artists: credits(&track.artists),
            });
        }
    }
    (!discs.is_empty()).then(|| sort::Edition {
        id: edition.id,
        date: edition.date.as_deref().and_then(|date| date.parse().ok()),
        official: edition.status.as_deref() == Some("Official"),
        discs,
    })
}

fn has_audio(medium: &Medium) -> bool {
    const VIDEO: &[&str] = &[
        "dvd",
        "dvd-video",
        "hd-dvd",
        "vhs",
        "vcd",
        "svcd",
        "cdv",
        "laserdisc",
        "umd",
        "betamax",
    ];
    let format = medium.format.as_deref().unwrap_or("").to_ascii_lowercase();
    // `12" LaserDisc`, `DualDisc (DVD-Video side)`; `Blu-ray` and
    // `Blu-ray-R`.
    let is = |video: &&str| format.split([' ', '(', ')']).any(|word| word == *video);
    !medium.tracks.is_empty() && !VIDEO.iter().any(is) && !format.starts_with("blu-ray")
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};
    use uuid::Uuid;

    use super::*;

    fn medium(position: u32, format: &str) -> Value {
        let id = Uuid::from_u128(u128::from(position));
        json!({ "position": position, "format": format, "tracks": [{
            "id": id, "recording": id, "position": 1, "title": "One",
            "lengthMs": 1000, "artists": [],
        }] })
    }

    fn details(media: &Value) -> Details {
        serde_json::from_value(json!({
            "order": {
                "id": 1, "releaseGroup": Uuid::from_u128(9), "title": "Album",
                "primaryType": "ep", "secondaryTypes": ["live", "dj_mix", "field_recording"],
                "releaseDate": "1997-05-01", "releaseDatePrecision": "month", "delivery": 1,
                "status": "delivered",
            },
            "artists": [{ "id": Uuid::from_u128(8), "name": "Band", "join": "" }],
            "editions": [{ "id": Uuid::from_u128(7), "date": "1997", "status": "Official",
                "media": media }],
            "editionsComplete": true,
        }))
        .unwrap()
    }

    #[test]
    fn types_and_dates_become_those_of_musicbrainz() {
        let album = album(&details(&json!([medium(1, "CD")]))).unwrap();
        assert!(album.complete);
        assert_eq!(album.types, ["EP", "Live", "DJ-mix", "Field recording"]);
        assert_eq!(album.first_release.unwrap().to_string(), "1997-05");
        assert!(album.editions[0].official);
        assert_eq!(album.editions[0].date.unwrap().to_string(), "1997");
    }

    #[test]
    fn video_is_no_disc_and_the_others_keep_their_numbers() {
        let discs = |media: Value| {
            let album = album(&details(&media))?;
            let discs = album.editions[0].discs.iter().map(Vec::len);
            Some(discs.collect::<Vec<_>>())
        };
        let (cd, dvd) = (|at| medium(at, "CD"), |at| medium(at, "DVD-Video"));
        assert_eq!(discs(json!([cd(1), dvd(2)])), Some(vec![1]));
        assert_eq!(discs(json!([dvd(1), cd(2)])), Some(vec![0, 1]));
        assert_eq!(discs(json!([medium(1, "Blu-ray"), dvd(2)])), None);
        let dual = ["DualDisc (CD side)", "DualDisc (DVD-Video side)"];
        assert_eq!(
            discs(json!([medium(1, dual[0]), medium(2, dual[1])])),
            Some(vec![1])
        );
        let audio = [medium(1, "DVD-Audio"), medium(2, "12\" Vinyl")];
        assert_eq!(discs(json!(audio)), Some(vec![1, 1]));
        assert_eq!(discs(json!([cd(4_000_000_000)])), None);
    }

    #[test]
    fn an_edition_without_recordings_is_none() {
        let mut bare = medium(1, "CD");
        bare["tracks"][0]["recording"] = Value::Null;
        let mut details = details(&json!([bare]));
        assert!(album(&details).is_none());
        // Beside another one, it is missed; one of videos is not.
        let edition = |media: Value| {
            let edition = json!({ "id": Uuid::from_u128(6), "date": null, "status": null,
                                  "media": media });
            serde_json::from_value::<Edition>(edition).unwrap()
        };
        details.editions.push(edition(json!([medium(1, "CD")])));
        assert!(!album(&details).unwrap().complete);
        details.editions[0] = edition(json!([medium(1, "DVD-Video")]));
        assert!(album(&details).unwrap().complete);
    }
}
