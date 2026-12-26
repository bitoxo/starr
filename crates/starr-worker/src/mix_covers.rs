//! The covers of mixes: one short word on one calm colour, like a departure
//! board; for "Your mixes" record spines in the mix's own colours above the
//! number of the mix; for "Already here, never heard" a record coming out
//! below the word, the whole cover being its sleeve; for "Around an artist"
//! a one-ink print of the artist's name; for an occasion contour lines above
//! its word ([`contours`]). Music apps show covers small, with the mix's
//! title beside them, so a cover has to be told from its neighbours at 48 px
//! and says nothing the title says better.
//!
//! [`draw`] is plain computing (no IO, no system fonts) and takes a few
//! milliseconds in a release build: async code calls [`of_edition`] or
//! [`drawn`], which put it on a blocking thread.

use std::fmt::Write as _;

use chrono::Weekday;
use resvg::tiny_skia::{Pixmap, Transform};
use resvg::usvg::{self, Font, FontData, FontKey, FontResolver, Node, Options, Resolvers, Tree};
use starr_core::language::Language;
use starr_db::mixes::StoredEdition;
use starr_mix::{About, Occasion, PartOfDay, Period};

use crate::mixes;

mod contours;

/// Covers are square, with sides of so many pixels.
pub const SIDE: u32 = 1000;

/// Bricolage Grotesque in the one cut covers use, with capitals, digits and
/// what artists' names need in European languages in Latin script; `make.sh`
/// beside it makes the file.
const FONT: &[u8] = include_bytes!("../assets/bricolage-grotesque/covers.ttf");
/// The height of its capitals, in thousandths of the type size.
const CAPITALS: u32 = 660;

#[derive(Debug, thiserror::Error)]
pub enum MixCoverError {
    #[error("there is no month {0}")]
    NoSuchMonth(u32),
    #[error("the cover's SVG is not valid: {0}")]
    Svg(#[from] usvg::Error),
    #[error("no image of {SIDE} px")]
    Size,
    #[error("the cover could not be written as PNG: {0}")]
    Png(String),
    #[error("drawing stopped unexpectedly")]
    Stopped,
    #[error("not even the fixed word fits on the cover")]
    NoLettering,
}

/// The cover of a stored mix, on the music server and on the member's page
/// alike. `None` if this release cannot read what the mix is about.
pub async fn of_edition(
    edition: &StoredEdition,
    language: Language,
) -> Result<Option<Vec<u8>>, MixCoverError> {
    let Some(about) = mixes::about(edition) else {
        return Ok(None);
    };
    drawn(about, language, edition.seed).await.map(Some)
}

/// [`draw`] on a blocking thread.
pub(crate) async fn drawn(
    about: About,
    language: Language,
    seed: u64,
) -> Result<Vec<u8>, MixCoverError> {
    tokio::task::spawn_blocking(move || draw(&about, language, seed))
        .await
        .map_err(|_| MixCoverError::Stopped)?
}

/// The cover of a mix, as a PNG of [`SIDE`] pixels. The same input always
/// gives the same picture. `seed` picks one of three
/// close shades of the cover's colour: side by side they differ a little, and
/// the mix stays the one the member knows.
pub fn draw(about: &About, language: Language, seed: u64) -> Result<Vec<u8>, MixCoverError> {
    let tree = layout(&svg(about, language, seed)?)?;
    let mut image = Pixmap::new(SIDE, SIDE).ok_or(MixCoverError::Size)?;
    resvg::render(&tree, Transform::identity(), &mut image.as_mut());
    image
        .encode_png()
        .map_err(|err| MixCoverError::Png(err.to_string()))
}

fn layout(svg: &str) -> Result<Tree, usvg::Error> {
    let resolvers = Resolvers {
        font: &OneFont,
        ..Resolvers::default()
    };
    Tree::from_str(svg, &Options::default(), &resolvers)
}

/// All text is in [`FONT`], whatever the machine has installed.
struct OneFont;

impl FontResolver for OneFont {
    fn select_font(&self, _: &Font) -> Option<FontKey> {
        Some(FontKey(0))
    }

    fn select_fallback(&self, _: char, _: &Font, _: &[FontKey]) -> Option<FontKey> {
        None
    }

    fn load(&self, _: FontKey) -> Option<FontData> {
        Some(FontData::new(FONT, 0))
    }
}

fn svg(about: &About, language: Language, seed: u64) -> Result<String, MixCoverError> {
    let ground = ground(about)?.shade(seed);
    if let About::AroundArtist { artist, .. } = about {
        return Ok(print(ground, &lettering(&artist.0, language)?, seed));
    }
    // Fixed words and numbers; escaped all the same.
    let word = escaped(&word(about, language)?);
    if let About::YourMix { slot, .. } = about {
        let spines = palette(*slot).iter().enumerate();
        let spines: Vec<Colour> = spines
            .filter(|(n, _)| *n != BAND)
            .map(|(_, colour)| *colour)
            .collect();
        return Ok(shelf(&spines, ground, &word, seed));
    }
    if let About::NeverHeard { .. } = about {
        return Ok(sleeve(ground, &word, seed));
    }
    if let About::Occasion { occasion, .. } = about {
        return Ok(contours::contours(*occasion, ground, &word, seed));
    }
    let ink = ground.ink();
    let size = type_size(&word);
    let middle = SIDE / 2;
    let baseline = middle + size * CAPITALS / 2000;
    // The gap between the two flaps of the board, and the lower one's edge.
    let gap = middle - 6;
    let edge = middle + 6;
    Ok(format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="{SIDE}" height="{SIDE}">
<rect width="{SIDE}" height="{SIDE}" fill="{ground}"/>
<text x="{middle}" y="{baseline}" text-anchor="middle" font-size="{size}" fill="{ink}">{word}</text>
<rect y="{gap}" width="{SIDE}" height="12" fill="{ground}"/>
<rect y="{edge}" width="{SIDE}" height="3" fill="{ink}" fill-opacity="0.25"/>
</svg>"#,
        ground = ground.hex(),
        ink = ink.hex(),
    ))
}

/// Where the shelf of spines ends and the calm band with the number begins.
const SHELF: u32 = 560;

/// The type of the number under the shelf: its capitals fill the band but
/// for the margin.
const SHELF_TYPE: u32 = 430;

/// Record spines side by side, of the mix's colours, and its number on a
/// band of `ground` below them. `seed` sets their widths and which one stands
/// out, so every edition looks a little different and the colours stay.
fn shelf(spines: &[Colour], ground: Colour, word: &str, seed: u64) -> String {
    let widths: Vec<u64> = (0..)
        .zip(spines)
        .map(|(n, _)| 600 + spread(seed, n) % 900)
        .collect();
    let total: u64 = widths.iter().sum();
    let up = usize::try_from(spread(seed, u64::MAX) % 3).unwrap_or(0) + spines.len() / 2;
    let paper = ground.hex();
    let mut left = 0;
    let mut body = String::new();
    for (n, (colour, width)) in spines.iter().zip(&widths).enumerate() {
        let width = width * u64::from(SIDE) / total;
        let top = if n == up { 40 } else { 130 };
        // Writing to a `String` cannot fail.
        let _ = write!(
            body,
            r#"<rect x="{left}" y="{top}" width="{w}" height="{h}" fill="{colour}"/>
<rect x="{lx}" y="{label}" width="{lw}" height="12" fill="{paper}" fill-opacity="0.75"/>
"#,
            colour = colour.hex(),
            w = width.saturating_sub(6),
            h = u64::from(SHELF) - top,
            lx = left + width / 4,
            label = top + 60,
            lw = width / 2,
        );
        left += width;
    }
    let middle = SIDE / 2;
    // The capitals in the middle of the band.
    let baseline = SHELF + u32::midpoint(SIDE - SHELF, SHELF_TYPE * CAPITALS / 1000);
    format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="{SIDE}" height="{SIDE}">
<rect width="{SIDE}" height="{SIDE}" fill="{ground}"/>
{body}<text x="{middle}" y="{baseline}" text-anchor="middle" font-size="{SHELF_TYPE}" fill="{ink}">{word}</text>
</svg>"#,
        ground = ground.hex(),
        ink = ground.ink().hex(),
    )
}

/// Where the record comes out of the bottom of the sleeve. The sleeve is the
/// whole cover, so it needs no edge of its own: a line would blur at 48 px.
const RECORD_TOP: u32 = 640;

/// The word above a record that comes out of its sleeve, a little further
/// or less with every edition. The record is nearly as dark as the ink, its
/// label in Starr's own light.
fn sleeve(ground: Colour, word: &str, seed: u64) -> String {
    let size = type_size(word);
    let middle = SIDE / 2;
    // The word in the middle of the calm part above the record.
    let baseline = u32::midpoint(RECORD_TOP, size * CAPITALS / 1000);
    let out = u32::try_from(spread(seed, 0) % 60).unwrap_or(0);
    let radius = 460;
    let centre = RECORD_TOP - out + radius;
    let ink = ground.ink().hex();
    let paper = PAPER.hex();
    let mut grooves = String::new();
    for r in [400, 340, 280] {
        // Writing to a `String` cannot fail.
        let _ = writeln!(
            grooves,
            r#"<circle cx="{middle}" cy="{centre}" r="{r}" fill="none" stroke="{paper}" stroke-opacity="0.12" stroke-width="4"/>"#
        );
    }
    format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="{SIDE}" height="{SIDE}">
<rect width="{SIDE}" height="{SIDE}" fill="{ground}"/>
<text x="{middle}" y="{baseline}" text-anchor="middle" font-size="{size}" fill="{ink}">{word}</text>
<circle cx="{middle}" cy="{centre}" r="{radius}" fill="{record}"/>
{grooves}<circle cx="{middle}" cy="{centre}" r="170" fill="{label}"/>
</svg>"#,
        ground = ground.hex(),
        record = RECORD.hex(),
        label = LABEL.hex(),
    )
}

/// The record, and its label: Starr's polaris.
const RECORD: Colour = Colour(0x24, 0x1F, 0x1A);
const LABEL: Colour = Colour(0xF3, 0xC4, 0x6B);

/// The sleeve of "Already here, never heard": fresh mint, a colour no
/// other cover has.
const SLEEVE: Colour = Colour(0x6C, 0xEA, 0xC0);

/// The ink of "Around an artist": ultramarine, as a print shop has it, and
/// no other cover's colour.
const PRINT: Colour = Colour(0x28, 0x40, 0xE8);

/// The space the lettering keeps from the sides.
const MARGIN: u32 = 64;

/// The type is never smaller than this ...
const MIN_TYPE: u32 = 150;

/// ... and at most this large on one line, as the four letters of other
/// covers ...
const ONE_LINE: u32 = 430;

/// ... or on each of two, so that accents on the upper one keep the margin.
const TWO_LINES: u32 = 260;

/// From one line's baseline to the next, in thousandths of the type size.
const LINE_HEIGHT: u32 = 900;

/// Where the print fades into the paper below the lettering.
const HALFTONE_TOP: u32 = 660;

/// A name as it is printed, in capitals: on one line or two, the same size.
#[derive(Clone, PartialEq, Eq)]
struct Lettering {
    lines: Vec<String>,
    size: u32,
}

/// Names no artist: what a member listens to stays out of logs.
impl std::fmt::Debug for Lettering {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Lettering({} lines, {})", self.lines.len(), self.size)
    }
}

/// How the cover of "Around an artist" writes the artist's name: in
/// capitals, never smaller than [`MIN_TYPE`], on one line or two between
/// words, whichever is larger; else with a hyphen in one long word; else as
/// the initials of its words. A name with characters the typeface lacks, as
/// in other scripts, gets a fixed word. Accents written apart from their
/// letters are joined to them in the layout, where the typeface has the
/// letter with its accent.
fn lettering(name: &str, language: Language) -> Result<Lettering, MixCoverError> {
    let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
    let name = name.to_uppercase();
    let words: Vec<&str> = name.split(' ').collect();
    let one = largest(std::slice::from_ref(&name), ONE_LINE)?;
    let between: Vec<[String; 2]> = (1..words.len())
        .map(|at| [words[..at].join(" "), words[at..].join(" ")])
        .collect();
    let two = largest_of(&between)?;
    match (one, two) {
        (Some(one), Some(two)) if two.size > one.size => return Ok(two),
        (Some(one), _) => return Ok(one),
        (None, Some(two)) => return Ok(two),
        (None, None) => {}
    }
    if let [word] = words.as_slice() {
        let chars: Vec<char> = word.chars().collect();
        let hyphenated: Vec<[String; 2]> = (3..chars.len().saturating_sub(2))
            .map(|at| {
                let first: String = chars[..at].iter().collect();
                [format!("{first}-"), chars[at..].iter().collect()]
            })
            .collect();
        if let Some(two) = largest_of(&hyphenated)? {
            return Ok(two);
        }
    }
    if words.len() > 1 {
        let initials: String = words
            .iter()
            .filter_map(|word| word.chars().find(|c| c.is_alphanumeric()))
            .collect();
        if let Some(initials) = largest(&[initials], ONE_LINE)? {
            return Ok(initials);
        }
    }
    let fixed = match language {
        Language::English => "ARTIST",
        Language::German => "KÜNSTLER",
    };
    largest(&[fixed.to_owned()], ONE_LINE)?.ok_or(MixCoverError::NoLettering)
}

/// Of ways to write a name on two lines, the one with the largest type.
fn largest_of(ways: &[[String; 2]]) -> Result<Option<Lettering>, MixCoverError> {
    let mut best: Option<Lettering> = None;
    for lines in ways {
        if let Some(two) = largest(lines, TWO_LINES)?
            && best.as_ref().is_none_or(|best| two.size > best.size)
        {
            best = Some(two);
        }
    }
    Ok(best)
}

/// `lines` in the largest type up to `most` in which each keeps the margin;
/// `None` if that is smaller than [`MIN_TYPE`] or the typeface lacks a
/// character.
fn largest(lines: &[String], most: u32) -> Result<Option<Lettering>, MixCoverError> {
    let mut size = most;
    for line in lines {
        match fitting(line)? {
            Some(fits) => size = size.min(fits),
            None => return Ok(None),
        }
    }
    Ok((size >= MIN_TYPE).then(|| Lettering {
        lines: lines.to_vec(),
        size,
    }))
}

/// The largest type size in which `line` keeps the margin on both sides;
/// `None` if it is empty or the typeface lacks one of its characters.
fn fitting(line: &str) -> Result<Option<u32>, MixCoverError> {
    // The width grows with the size: measured once, at this one.
    const PROBE: u32 = 100;
    // What XML cannot hold, as control characters in a tag, the typeface
    // lacks too.
    let unwritable = |c: char| c.is_control() || matches!(c, '\u{FFFE}' | '\u{FFFF}');
    if line.is_empty() || line.chars().any(unwritable) {
        return Ok(None);
    }
    let tree = layout(&format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="{SIDE}" height="{SIDE}">
<text x="0" y="{SIDE}" font-size="{PROBE}">{}</text>
</svg>"#,
        escaped(line)
    ))?;
    let text = tree.root().children().iter().find_map(|node| match node {
        Node::Text(text) => Some(text),
        _ => None,
    });
    let Some(text) = text else {
        return Ok(None);
    };
    let mut glyphs = text
        .layouted()
        .iter()
        .flat_map(|span| &span.positioned_glyphs);
    // Glyph 0 is the box for a missing character.
    if glyphs.any(|glyph| glyph.id.0 == 0) {
        return Ok(None);
    }
    let Some(outline) = text.flattened().bounding_box() else {
        return Ok(None);
    };
    let width = f64::from(outline.width());
    // A few pixels to spare for the edges of the letters.
    let room = f64::from(SIDE - 2 * MARGIN - 4) * f64::from(PROBE);
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // at most SIDE
    let size = (room / width).floor().min(f64::from(SIDE)) as u32;
    Ok(Some(size))
}

/// Text as it can stand in an SVG document.
fn escaped(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => escaped.push_str("&amp;"),
            '<' => escaped.push_str("&lt;"),
            '>' => escaped.push_str("&gt;"),
            '"' => escaped.push_str("&quot;"),
            '\'' => escaped.push_str("&apos;"),
            c => escaped.push(c),
        }
    }
    escaped
}

/// The distance between the dots of the halftone.
const DOT_STEP: u32 = 36;

/// The artist's name cut out of the ink, in the calm part above the print's
/// halftone, whose dots of paper grow towards the bottom edge. `seed`
/// shifts the screen, so every edition looks a little different.
fn print(ground: Colour, lettering: &Lettering, seed: u64) -> String {
    let paper = ground.ink().hex();
    let size = lettering.size;
    let middle = SIDE / 2;
    let capitals = size * CAPITALS / 1000;
    let advance = size * LINE_HEIGHT / 1000;
    let count = u32::try_from(lettering.lines.len()).unwrap_or(1);
    // The lines in the middle of the calm part.
    let block = capitals + advance * count.saturating_sub(1);
    let first = HALFTONE_TOP.saturating_sub(block) / 2 + capitals;
    let mut lines = String::new();
    for (n, line) in (0..).zip(&lettering.lines) {
        // Writing to a `String` cannot fail.
        let _ = writeln!(
            lines,
            r#"<text x="{middle}" y="{y}" text-anchor="middle" font-size="{size}" fill="{paper}">{line}</text>"#,
            y = first + advance * n,
            line = escaped(line),
        );
    }
    let shift = u32::try_from(spread(seed, 0) % u64::from(DOT_STEP)).unwrap_or(0);
    let depth = f64::from(SIDE - HALFTONE_TOP);
    let mut dots = String::new();
    let rows = (SIDE - HALFTONE_TOP) / DOT_STEP + 1;
    for row in 0..rows {
        let y = HALFTONE_TOP + DOT_STEP / 2 + row * DOT_STEP;
        let down = f64::from(y - HALFTONE_TOP) / depth;
        let radius = 2.0 + 24.0 * down.powf(1.5);
        let offset = if row % 2 == 0 { 0 } else { DOT_STEP / 2 };
        // From the dot left of the edge: the large ones reach over it.
        let first = (shift + offset) % DOT_STEP;
        for x in (i64::from(first) - i64::from(DOT_STEP)..i64::from(SIDE + DOT_STEP))
            .step_by(DOT_STEP as usize)
        {
            let _ = writeln!(
                dots,
                r#"<circle cx="{x}" cy="{y}" r="{radius:.1}" fill="{paper}"/>"#
            );
        }
    }
    format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="{SIDE}" height="{SIDE}">
<rect width="{SIDE}" height="{SIDE}" fill="{ground}"/>
{lines}{dots}</svg>"#,
        ground = ground.hex(),
    )
}

/// A number that depends on both, evenly spread: one round of `SplitMix64`.
fn spread(seed: u64, value: u64) -> u64 {
    let mut z = seed
        .wrapping_add(value.wrapping_mul(0x9E37_79B9_7F4A_7C15))
        .wrapping_add(0x9E37_79B9_7F4A_7C15);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

/// The largest type in which every word of that length keeps the margin of 64
/// on both sides. One size per length, so that covers of a kind look alike.
fn type_size(word: &str) -> u32 {
    match word.chars().count() {
        ..=2 => 720,
        3 => 500,
        // The longest there is: years, "MÄRZ" and "LOOP".
        _ => 430,
    }
}

/// What the cover says. Days and months are cut short: in full, "SEPTEMBER"
/// would be a third as high.
fn word(about: &About, language: Language) -> Result<String, MixCoverError> {
    Ok(match about {
        About::OnRepeat { .. } => "LOOP".to_owned(),
        About::BackThen { period, .. } => match *period {
            Period::Year(year) => year.to_string(),
            Period::Month { month, .. } => of_month(month, months(language))?.to_owned(),
        },
        About::YourDay { weekday, .. } => day(*weekday, language).to_owned(),
        // Its number: it stays with the corner, as its colours do.
        About::YourMix { slot, .. } => slot.to_string(),
        About::NeverHeard { .. } => match language {
            Language::English => "NEW",
            Language::German => "NEU",
        }
        .to_owned(),
        About::AroundArtist { artist, .. } => lettering(&artist.0, language)?.lines.join(" "),
        About::Occasion { occasion, .. } => match (occasion, language) {
            (Occasion::WindDown, Language::English) => "CALM",
            (Occasion::WindDown, Language::German) => "RUHE",
            (Occasion::Party, _) => "PARTY",
            (Occasion::Sport, _) => "SPORT",
        }
        .to_owned(),
    })
}

const fn months(language: Language) -> &'static [&'static str; 12] {
    match language {
        Language::English => &[
            "JAN", "FEB", "MAR", "APR", "MAY", "JUN", "JUL", "AUG", "SEP", "OCT", "NOV", "DEC",
        ],
        Language::German => &[
            "JAN", "FEB", "MÄRZ", "APR", "MAI", "JUN", "JUL", "AUG", "SEP", "OKT", "NOV", "DEZ",
        ],
    }
}

const fn day(day: Weekday, language: Language) -> &'static str {
    match (language, day) {
        (Language::English, Weekday::Mon) => "MON",
        (Language::English, Weekday::Tue) => "TUE",
        (Language::English, Weekday::Wed) => "WED",
        (Language::English, Weekday::Thu) => "THU",
        (Language::English, Weekday::Fri) => "FRI",
        (Language::English, Weekday::Sat) => "SAT",
        (Language::English, Weekday::Sun) => "SUN",
        (Language::German, Weekday::Mon) => "MO",
        (Language::German, Weekday::Tue) => "DI",
        (Language::German, Weekday::Wed) => "MI",
        (Language::German, Weekday::Thu) => "DO",
        (Language::German, Weekday::Fri) => "FR",
        (Language::German, Weekday::Sat) => "SA",
        (Language::German, Weekday::Sun) => "SO",
    }
}

/// The entry of a month; January is 1.
fn of_month<T: Copy>(month: u32, entries: &[T; 12]) -> Result<T, MixCoverError> {
    (1..)
        .zip(entries)
        .find(|(n, _)| *n == month)
        .map(|(_, entry)| *entry)
        .ok_or(MixCoverError::NoSuchMonth(month))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Colour(u8, u8, u8);

const INK: Colour = Colour(0x17, 0x13, 0x0F);
const PAPER: Colour = Colour(0xFF, 0xF3, 0xE2);

const ON_REPEAT: Colour = Colour(0x58, 0xB8, 0xA4);

/// From January to December, no two alike. Years go through the same twelve.
const MONTHS: [Colour; 12] = [
    Colour(0xB1, 0xAC, 0x9C),
    Colour(0x79, 0x36, 0x5C),
    Colour(0x9F, 0xBF, 0x5B),
    Colour(0xF4, 0xB8, 0xC4),
    Colour(0x44, 0x75, 0x31),
    Colour(0xF2, 0xDD, 0x44),
    Colour(0xF5, 0x70, 0x5A),
    Colour(0x14, 0x6D, 0x86),
    Colour(0x80, 0x63, 0x18),
    Colour(0xD1, 0x83, 0x30),
    Colour(0x76, 0x66, 0x69),
    Colour(0x25, 0x4D, 0x3F),
];

/// The cover's colour. A part of the day has no word of its own, the light
/// tells it: early sun, blue sky, sunset, night.
fn ground(about: &About) -> Result<Colour, MixCoverError> {
    match about {
        About::OnRepeat { .. } => Ok(ON_REPEAT),
        About::BackThen { period, .. } => of_month(
            match *period {
                Period::Year(year) => year.rem_euclid(12).unsigned_abs() + 1,
                Period::Month { month, .. } => month,
            },
            &MONTHS,
        ),
        About::YourDay { part, .. } => Ok(match part {
            PartOfDay::Morning => Colour(0xF2, 0xB4, 0x41),
            PartOfDay::Afternoon => Colour(0x6D, 0xB0, 0xE2),
            PartOfDay::Evening => Colour(0xA6, 0x3D, 0x2F),
            PartOfDay::Night => Colour(0x25, 0x40, 0x7A),
        }),
        About::YourMix { slot, .. } => Ok(palette(*slot)[BAND]),
        About::NeverHeard { .. } => Ok(SLEEVE),
        About::AroundArtist { .. } => Ok(PRINT),
        // Dusk, neon and signal orange: apart from each other and from the
        // mixes a member always has.
        About::Occasion { occasion, .. } => Ok(match occasion {
            Occasion::WindDown => Colour(0x2B, 0x6F, 0xA0),
            Occasion::Party => Colour(0xF2, 0x6C, 0xA7),
            Occasion::Sport => Colour(0xFF, 0x5A, 0x1F),
        }),
    }
}

/// Which colour of a palette the band under the spines is.
const BAND: usize = 2;

/// The colours of each of "Your mixes", by slot from 1: the band's, then
/// those of the spines. Neither the ink nor the paper is among them.
const PALETTES: [[Colour; 7]; 5] = [
    [
        Colour(0x2F, 0x4B, 0x6E),
        Colour(0xC9, 0x55, 0x3D),
        Colour(0xE3, 0xA2, 0x3B),
        Colour(0x23, 0x32, 0x3A),
        Colour(0x7F, 0xA0, 0x8C),
        Colour(0xD9, 0xC4, 0xA0),
        Colour(0x8C, 0x2F, 0x39),
    ],
    [
        Colour(0x1D, 0x2B, 0x53),
        Colour(0x3A, 0x5B, 0xC7),
        Colour(0x7B, 0xC4, 0xE8),
        Colour(0x14, 0x21, 0x3D),
        Colour(0xE0, 0x55, 0x9A),
        Colour(0x5B, 0x3F, 0xA0),
        Colour(0x22, 0xA6, 0x99),
    ],
    [
        Colour(0x25, 0x4D, 0x3F),
        Colour(0x44, 0x75, 0x31),
        Colour(0x6F, 0xBF, 0x5F),
        Colour(0xD9, 0xC4, 0xA0),
        Colour(0x3C, 0x6E, 0x71),
        Colour(0x80, 0x63, 0x18),
        Colour(0xF2, 0xDD, 0x44),
    ],
    [
        Colour(0x8C, 0x2F, 0x39),
        Colour(0xF5, 0x70, 0x5A),
        Colour(0xF4, 0xB8, 0xC4),
        Colour(0x79, 0x36, 0x5C),
        Colour(0xE0, 0x7A, 0x5F),
        Colour(0x23, 0x32, 0x3A),
        Colour(0xD9, 0xC4, 0xA0),
    ],
    [
        Colour(0x3C, 0x6E, 0x71),
        Colour(0xF5, 0x70, 0x5A),
        Colour(0x5C, 0x14, 0x08),
        Colour(0xD9, 0xC4, 0xA0),
        Colour(0x86, 0x98, 0x9E),
        Colour(0xE3, 0xA2, 0x3B),
        Colour(0x7B, 0xC4, 0xE8),
    ],
];

/// The palette of a slot; one the engine does not give gets the last.
fn palette(slot: u8) -> &'static [Colour; 7] {
    let index = usize::from(slot.clamp(1, 5)) - 1;
    &PALETTES[index]
}

impl Colour {
    /// One of three shades. They only ever move away from the ink, so the
    /// word stays as readable as on the colour itself.
    fn shade(self, seed: u64) -> Self {
        let percent = match seed % 3 {
            0 => 0,
            1 => 7,
            _ => 14,
        };
        let away = if self.ink() == INK { 255 } else { 0 };
        let mix = |channel: u8| {
            let mixed = (u32::from(channel) * (100 - percent) + away * percent) / 100;
            u8::try_from(mixed).unwrap_or(u8::MAX)
        };
        Self(mix(self.0), mix(self.1), mix(self.2))
    }

    /// The colour of a word on this one.
    fn ink(self) -> Self {
        let Self(r, g, b) = self;
        // Perceived brightness; the tests check the contrast it leads to.
        let brightness = (u32::from(r) * 299 + u32::from(g) * 587 + u32::from(b) * 114) / 1000;
        if brightness > 128 { INK } else { PAPER }
    }

    fn hex(self) -> String {
        format!("#{:02X}{:02X}{:02X}", self.0, self.1, self.2)
    }
}

#[cfg(test)]
mod tests;
