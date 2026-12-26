//! The covers of the mixes for an occasion: contour lines, as on a map,
//! above the word.

use std::fmt::Write as _;

use starr_mix::Occasion;

use super::{CAPITALS, Colour, SIDE, spread};

/// Where the map ends and the calm band with the word begins.
pub(super) const MAP: u32 = 650;

/// The type of all four words: in it the longest, "PARTY" and "SPORT", keep
/// the margin.
pub(super) const TYPE: u32 = 350;

/// The map reaches over the edges by so much, so that no line ends within
/// the cover.
const BEYOND: f64 = 50.0;

/// So many squares on each side of the map; within one, a line is straight.
const SQUARES: u32 = 72;

/// A hill: where it is, how far it reaches to the sides and up and down, and
/// how high it is.
struct Peak {
    x: f64,
    y: f64,
    wide: f64,
    deep: f64,
    high: f64,
}

const fn peak(x: f64, y: f64, wide: f64, deep: f64, high: f64) -> Peak {
    Peak {
        x,
        y,
        wide,
        deep,
        high,
    }
}

/// Wide, slow rings.
const CALM: [Peak; 2] = [
    peak(230.0, 130.0, 560.0, 210.0, 1.0),
    peak(800.0, 520.0, 420.0, 130.0, 0.55),
];
/// Many small peaks close together.
const PARTY: [Peak; 5] = [
    peak(220.0, 220.0, 150.0, 140.0, 1.0),
    peak(530.0, 430.0, 150.0, 140.0, 1.0),
    peak(800.0, 210.0, 150.0, 150.0, 1.0),
    peak(150.0, 540.0, 110.0, 100.0, 0.8),
    peak(880.0, 540.0, 110.0, 100.0, 0.8),
];
/// Steep summits.
const SPORT: [Peak; 3] = [
    peak(300.0, 310.0, 130.0, 170.0, 1.0),
    peak(660.0, 400.0, 150.0, 190.0, 1.15),
    peak(860.0, 170.0, 120.0, 120.0, 0.7),
];

/// The hills of an occasion, and the heights that get a line.
const fn land(occasion: Occasion) -> (&'static [Peak], &'static [f64]) {
    match occasion {
        Occasion::WindDown => (&CALM, &[0.12, 0.22, 0.33, 0.45, 0.58, 0.72, 0.88]),
        Occasion::Party => (&PARTY, &[0.18, 0.34, 0.5, 0.66, 0.82]),
        Occasion::Sport => (&SPORT, &[0.12, 0.25, 0.4, 0.55, 0.7, 0.85, 1.0]),
    }
}

/// The hills of one edition: `seed` moves each a little and makes it wider
/// or higher, so that no two editions look the same.
fn hills(occasion: Occasion, seed: u64) -> Vec<Peak> {
    let (peaks, _) = land(occasion);
    (0..)
        .step_by(5)
        .zip(peaks)
        .map(|(n, peak)| {
            // From -1 to 1.
            let some = |of: u64| {
                let step = u32::try_from(spread(seed, n + of) % 2_001).unwrap_or(1_000);
                f64::from(step) / 1_000.0 - 1.0
            };
            Peak {
                x: peak.x + 55.0 * some(0),
                y: peak.y + 45.0 * some(1),
                wide: peak.wide * (1.0 + 0.15 * some(2)),
                deep: peak.deep * (1.0 + 0.15 * some(3)),
                high: peak.high * (1.0 + 0.08 * some(4)),
            }
        })
        .collect()
}

fn height(hills: &[Peak], (x, y): (f64, f64)) -> f64 {
    hills
        .iter()
        .map(|hill| {
            let (across, along) = ((x - hill.x) / hill.wide, (y - hill.y) / hill.deep);
            hill.high * (-(across * across + along * along)).exp()
        })
        .sum()
}

/// The path of all lines of the map, by marching squares: where a side of a
/// square goes from below a height to above it, that height's line crosses.
fn lines(occasion: Occasion, seed: u64) -> String {
    let hills = hills(occasion, seed);
    let step = (f64::from(SIDE) + 2.0 * BEYOND) / f64::from(SQUARES);
    let at = |n: u32| f64::from(n) * step - BEYOND;
    let corner = |x: u32, y: u32| {
        let place = (at(x), at(y));
        (place, height(&hills, place))
    };
    let mut path = String::new();
    // Down to the band, which covers the rest.
    for y in (0..SQUARES).take_while(|y| at(*y) < f64::from(MAP)) {
        for x in 0..SQUARES {
            let corners = [
                corner(x, y),
                corner(x + 1, y),
                corner(x + 1, y + 1),
                corner(x, y + 1),
            ];
            for level in land(occasion).1 {
                let crossings: Vec<(f64, f64)> = (0..4)
                    .filter_map(|side| {
                        let ((from, low), (to, high)) = (corners[side], corners[(side + 1) % 4]);
                        if (low < *level) == (high < *level) {
                            return None;
                        }
                        let part = (level - low) / (high - low);
                        Some((
                            from.0 + (to.0 - from.0) * part,
                            from.1 + (to.1 - from.1) * part,
                        ))
                    })
                    .collect();
                for [(ax, ay), (bx, by)] in crossings.as_chunks().0 {
                    // Writing to a `String` cannot fail.
                    let _ = write!(path, "M{ax:.0} {ay:.0}L{bx:.0} {by:.0}");
                }
            }
        }
    }
    path
}

/// The map of an occasion above its word.
pub(super) fn contours(occasion: Occasion, ground: Colour, word: &str, seed: u64) -> String {
    let middle = SIDE / 2;
    // The capitals in the middle of the band, a little higher for the margin.
    let baseline = MAP + u32::midpoint(SIDE - MAP, TYPE * CAPITALS / 1000) - 10;
    let ink = ground.ink().hex();
    let ground = ground.hex();
    // The lines are fainter than the word: it is what counts at 48 px.
    format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="{SIDE}" height="{SIDE}">
<rect width="{SIDE}" height="{SIDE}" fill="{ground}"/>
<path d="{lines}" fill="none" stroke="{ink}" stroke-opacity="0.8" stroke-width="12" stroke-linecap="round"/>
<rect y="{MAP}" width="{SIDE}" height="{below}" fill="{ground}"/>
<text x="{middle}" y="{baseline}" text-anchor="middle" font-size="{TYPE}" fill="{ink}">{word}</text>
</svg>"#,
        lines = lines(occasion, seed),
        below = SIDE - MAP,
    )
}
