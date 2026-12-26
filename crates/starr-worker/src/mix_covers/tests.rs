use resvg::usvg::Node;

use super::*;

const WEEKDAYS: [Weekday; 7] = [
    Weekday::Mon,
    Weekday::Tue,
    Weekday::Wed,
    Weekday::Thu,
    Weekday::Fri,
    Weekday::Sat,
    Weekday::Sun,
];
const PARTS: [PartOfDay; 4] = [
    PartOfDay::Morning,
    PartOfDay::Afternoon,
    PartOfDay::Evening,
    PartOfDay::Night,
];
const SEEDS: std::ops::Range<u64> = 0..3;

const ON_REPEAT_MIX: About = About::OnRepeat {
    since: 1_700_000_000,
    plays: 300,
};

const fn month(year: i32, month: u32) -> About {
    About::BackThen {
        period: Period::Month { year, month },
        plays: 300,
    }
}

const fn year(year: i32) -> About {
    About::BackThen {
        period: Period::Year(year),
        plays: 300,
    }
}

const fn your_day(weekday: Weekday, part: PartOfDay) -> About {
    About::YourDay {
        weekday,
        part,
        plays: 300,
    }
}

fn your_mix(slot: u8) -> About {
    About::YourMix {
        slot,
        artists: starr_mix::Names(vec!["Artist 1".to_owned(), "Artist 2".to_owned()]),
        plays: 300,
    }
}

fn your_mixes() -> impl Iterator<Item = About> {
    (1..=5).map(your_mix)
}

fn back_then() -> impl Iterator<Item = About> {
    (1..=12)
        .map(|m| month(2024, m))
        .chain((1999..=2099).map(year))
}

const NEVER_HEARD: About = About::NeverHeard {
    songs: 4_000,
    plays: 300,
};

const OCCASIONS: [Occasion; 3] = [Occasion::WindDown, Occasion::Party, Occasion::Sport];

const fn for_an(occasion: Occasion) -> About {
    About::Occasion {
        occasion,
        songs: 4_000,
    }
}

fn every_mix() -> Vec<About> {
    let days = WEEKDAYS
        .into_iter()
        .flat_map(|day| PARTS.map(|part| your_day(day, part)));
    std::iter::once(ON_REPEAT_MIX)
        .chain(back_then())
        .chain(days)
        .chain(your_mixes())
        .chain([NEVER_HEARD])
        .chain(OCCASIONS.map(for_an))
        .collect()
}

/// Every mix's cover, "Around an artist" too, whose word is a name.
fn every_cover() -> Vec<About> {
    let mut covers = every_mix();
    covers.push(around("Nova"));
    covers
}

fn image(about: &About, language: Language, seed: u64) -> Pixmap {
    Pixmap::decode_png(&draw(about, language, seed).unwrap()).unwrap()
}

fn pixel(image: &Pixmap, x: u32, y: u32) -> Colour {
    let pixel = image.pixel(x, y).unwrap().demultiply();
    assert_eq!(pixel.alpha(), 255);
    Colour(pixel.red(), pixel.green(), pixel.blue())
}

/// The box around all pixels in exactly the word's colour: left, top, right,
/// bottom. The board's fainter lines are not among them.
fn word_box(image: &Pixmap, ink: Colour) -> (u32, u32, u32, u32) {
    let mut found = (SIDE, SIDE, 0, 0);
    for (at, pixel) in (0..).zip(image.pixels()) {
        if (pixel.red(), pixel.green(), pixel.blue()) == (ink.0, ink.1, ink.2) {
            let (x, y) = (at % SIDE, at / SIDE);
            found.0 = found.0.min(x);
            found.1 = found.1.min(y);
            found.2 = found.2.max(x);
            found.3 = found.3.max(y);
        }
    }
    found
}

fn linear(Colour(r, g, b): Colour) -> [f64; 3] {
    [r, g, b].map(|channel| {
        let value = f64::from(channel) / 255.0;
        if value <= 0.04045 {
            value / 12.92
        } else {
            ((value + 0.055) / 1.055).powf(2.4)
        }
    })
}

/// The contrast ratio of WCAG 2.
fn contrast(one: Colour, other: Colour) -> f64 {
    let luminance = |colour| {
        let [r, g, b] = linear(colour);
        0.2126 * r + 0.7152 * g + 0.0722 * b
    };
    let (one, other) = (luminance(one), luminance(other));
    (one.max(other) + 0.05) / (one.min(other) + 0.05)
}

/// How different two colours look: their distance in `OKLab`, where 0.02 is
/// just visible side by side and black to white is 1.
fn distance(one: Colour, other: Colour) -> f64 {
    const TO_CONES: [[f64; 3]; 3] = [
        [0.412_221, 0.536_333, 0.051_446],
        [0.211_903, 0.680_700, 0.107_397],
        [0.088_302, 0.281_719, 0.629_979],
    ];
    const TO_LAB: [[f64; 3]; 3] = [
        [0.210_454, 0.793_618, -0.004_072],
        [1.977_998, -2.428_592, 0.450_594],
        [0.025_904, 0.782_772, -0.808_676],
    ];
    let times = |matrix: [[f64; 3]; 3], vector: [f64; 3]| {
        matrix.map(|row| row.iter().zip(vector).map(|(a, b)| a * b).sum::<f64>())
    };
    let lab = |colour| times(TO_LAB, times(TO_CONES, linear(colour)).map(f64::cbrt));
    let (one, other) = (lab(one), lab(other));
    one.iter()
        .zip(other)
        .map(|(a, b)| (a - b).powi(2))
        .sum::<f64>()
        .sqrt()
}

#[test]
fn the_svg_is_the_board_with_one_word() {
    let expected = r##"<svg xmlns="http://www.w3.org/2000/svg" width="1000" height="1000">
<rect width="1000" height="1000" fill="#F2B441"/>
<text x="500" y="737" text-anchor="middle" font-size="720" fill="#17130F">FR</text>
<rect y="494" width="1000" height="12" fill="#F2B441"/>
<rect y="506" width="1000" height="3" fill="#17130F" fill-opacity="0.25"/>
</svg>"##;
    let friday = your_day(Weekday::Fri, PartOfDay::Morning);
    assert_eq!(svg(&friday, Language::German, 0).unwrap(), expected);
}

#[test]
fn every_family_has_its_word_size_and_colours() {
    let cases = [
        (
            ON_REPEAT_MIX,
            Language::English,
            0,
            "LOOP",
            430,
            "#58B8A4",
            "#17130F",
        ),
        (
            ON_REPEAT_MIX,
            Language::German,
            0,
            "LOOP",
            430,
            "#58B8A4",
            "#17130F",
        ),
        (
            month(2024, 10),
            Language::English,
            0,
            "OCT",
            500,
            "#D18330",
            "#17130F",
        ),
        (
            month(2024, 10),
            Language::German,
            0,
            "OKT",
            500,
            "#D18330",
            "#17130F",
        ),
        (
            month(2024, 3),
            Language::German,
            0,
            "MÄRZ",
            430,
            "#9FBF5B",
            "#17130F",
        ),
        (
            year(2020),
            Language::German,
            0,
            "2020",
            430,
            "#447531",
            "#FFF3E2",
        ),
        // The shades: lighter under dark type, darker under light type.
        (
            ON_REPEAT_MIX,
            Language::German,
            1,
            "LOOP",
            430,
            "#63BCAA",
            "#17130F",
        ),
        (
            year(2020),
            Language::German,
            2,
            "2020",
            430,
            "#3A642A",
            "#FFF3E2",
        ),
        (
            your_day(Weekday::Sun, PartOfDay::Night),
            Language::English,
            0,
            "SUN",
            500,
            "#25407A",
            "#FFF3E2",
        ),
    ];
    for (about, language, seed, word, size, ground, ink) in cases {
        let svg = svg(&about, language, seed).unwrap();
        assert!(
            svg.contains(&format!(r#"height="1000" fill="{ground}"/>"#)),
            "{svg}"
        );
        assert!(
            svg.contains(&format!(r#"font-size="{size}" fill="{ink}">{word}</text>"#)),
            "{svg}"
        );
    }
}

#[test]
fn a_month_the_calendar_lacks_is_an_error() {
    for wrong in [0, 13] {
        let cover = draw(&month(2024, wrong), Language::English, 0);
        assert!(matches!(cover, Err(MixCoverError::NoSuchMonth(m)) if m == wrong));
    }
}

#[test]
fn every_word_is_large_and_keeps_the_margin() {
    let mut seen = std::collections::HashSet::new();
    for language in Language::ALL {
        for about in every_mix() {
            let word = word(&about, language).unwrap();
            if !seen.insert(word.clone()) {
                continue;
            }
            assert!(type_size(&word) >= MIN_TYPE, "{word}");
            let ink = ground(&about).unwrap().ink();
            let (left, top, right, bottom) = word_box(&image(&about, language, 0), ink);
            assert!(
                left >= MARGIN && right < SIDE - MARGIN,
                "{word}: {left} to {right}"
            );
            assert!(
                top >= MARGIN && bottom < SIDE - MARGIN,
                "{word}: {top} to {bottom}"
            );
            // In the middle, and capitals still 12 px high on a 48 px cover;
            // 11 px where the word has five letters or shares the cover.
            assert!(
                left.abs_diff(SIDE - right) <= 40,
                "{word}: {left} to {right}"
            );
            let least = if matches!(about, About::Occasion { .. }) {
                225
            } else {
                250
            };
            assert!(bottom - top >= least, "{word}: {top} to {bottom}");
        }
    }
    // 7 weekdays in each language, 101 years, "LOOP", 12 months of which
    // MAR, MAY, OCT and DEC differ in German, the numbers of "Your mixes",
    // "NEW" and "NEU", and "CALM", "RUHE", "PARTY" and "SPORT".
    assert_eq!(seen.len(), 14 + 101 + 1 + 16 + 5 + 2 + 4);
}

#[test]
fn the_typeface_has_every_character() {
    for language in Language::ALL {
        for about in every_cover() {
            let word = word(&about, language).unwrap();
            let tree = layout(&svg(&about, language, 0).unwrap()).unwrap();
            let glyphs: Vec<_> = tree
                .root()
                .children()
                .iter()
                .filter_map(|node| match node {
                    Node::Text(text) => Some(text),
                    _ => None,
                })
                .flat_map(|text| text.layouted())
                .flat_map(|span| &span.positioned_glyphs)
                .collect();
            assert_eq!(glyphs.len(), word.chars().count(), "{word}");
            // Glyph 0 is the box for a missing character.
            assert!(glyphs.iter().all(|glyph| glyph.id.0 != 0), "{word}");
        }
    }
}

#[test]
fn the_image_is_square_calm_and_small() {
    for (about, seed) in [
        (ON_REPEAT_MIX, 0),
        (month(2024, 10), 1),
        (your_day(Weekday::Mon, PartOfDay::Night), 2),
    ] {
        let png = draw(&about, Language::German, seed).unwrap();
        assert!(png.len() < 100_000, "{} bytes", png.len());
        let image = Pixmap::decode_png(&png).unwrap();
        assert_eq!((image.width(), image.height()), (SIDE, SIDE));
        let ground = ground(&about).unwrap().shade(seed);
        // Nothing but the ground around the word, and between the flaps.
        for at in 0..SIDE {
            assert_eq!(pixel(&image, at, 30), ground);
            assert_eq!(pixel(&image, at, SIDE - 30), ground);
            assert_eq!(pixel(&image, at, SIDE / 2), ground);
        }
    }
}

#[test]
fn every_word_stands_out_from_its_ground() {
    for about in every_cover() {
        for seed in SEEDS {
            let ground = ground(&about).unwrap();
            let shade = ground.shade(seed);
            assert_eq!(shade.ink(), ground.ink(), "{about:?}");
            let contrast = contrast(shade, shade.ink());
            assert!(contrast >= 4.5, "{about:?}, seed {seed}: {contrast:.2}");
        }
    }
}

#[test]
fn a_member_can_tell_their_mixes_apart_by_colour() {
    let shades = |about: &About| {
        let ground = ground(about).unwrap();
        SEEDS.map(move |seed| ground.shade(seed))
    };
    let apart = |one: &About, other: &About, least: f64| {
        for a in shades(one) {
            for b in shades(other) {
                let distance = distance(a, b);
                assert!(distance >= least, "{one:?}, {other:?}: {distance:.3}");
            }
        }
    };
    let days = PARTS.map(|part| your_day(Weekday::Fri, part));
    for other in every_cover().iter().filter(|about| **about != NEVER_HEARD) {
        apart(&NEVER_HEARD, other, 0.1);
    }
    for (n, day) in days.iter().enumerate() {
        apart(day, &ON_REPEAT_MIX, 0.08);
        for other in &days[n + 1..] {
            apart(day, other, 0.15);
        }
    }
    for then in back_then() {
        apart(&then, &ON_REPEAT_MIX, 0.08);
        for day in &days {
            apart(&then, day, 0.08);
        }
    }
    for m in 1..=12 {
        apart(&month(2024, m), &month(2024, m % 12 + 1), 0.1);
        for other in m + 1..=12 {
            apart(&month(2024, m), &month(2024, other), 0.08);
        }
    }
    for y in 1999..2099 {
        apart(&year(y), &year(y + 1), 0.1);
    }
}

#[test]
fn covers_stand_out_from_dark_and_light_apps() {
    for about in every_cover() {
        for seed in SEEDS {
            let shade = ground(&about).unwrap().shade(seed);
            for app in [Colour(0x0B, 0x0F, 0x15), Colour(0xFF, 0xFF, 0xFF)] {
                let distance = distance(shade, app);
                assert!(distance >= 0.15, "{about:?}, seed {seed}: {distance:.3}");
            }
        }
    }
}

#[test]
fn the_same_mix_and_seed_give_the_same_cover() {
    let about = month(2024, 10);
    let cover = |seed| draw(&about, Language::German, seed).unwrap();
    assert_eq!(cover(7), cover(7));
    assert_ne!(cover(7), cover(8));
    assert_ne!(cover(8), cover(9));
    assert_eq!(cover(7), cover(10));
    assert!(draw(&about, Language::German, u64::MAX).is_ok());
}

#[test]
fn your_mixes_have_record_spines_over_their_number() {
    const { assert!(SHELF_TYPE >= MIN_TYPE) };
    for slot in 1..=5 {
        let about = your_mix(slot);
        let svg = svg(&about, Language::English, 3).unwrap();
        assert!(
            svg.contains(&format!(r#"font-size="{SHELF_TYPE}""#))
                && svg.contains(&format!(">{slot}</text>")),
            "{svg}"
        );
        assert_eq!(svg.matches("<rect").count(), 1 + 2 * 6);
        let image = image(&about, Language::English, 3);
        let ground = ground(&about).unwrap().shade(3);
        // A calm band under the spines, and nothing but it beside the number.
        for at in 0..SIDE {
            assert_eq!(pixel(&image, at, SHELF + 20), ground);
            assert_eq!(pixel(&image, at, SIDE - 20), ground);
            assert_eq!(pixel(&image, at, 10), ground);
        }
        for x in [SIDE / 10, SIDE / 2, SIDE * 9 / 10] {
            assert_ne!(pixel(&image, x, SHELF - 10), ground, "slot {slot}");
        }
        let (_, top, _, _) = word_box(&image, ground.ink());
        assert!(top > SHELF + 20, "{top}");
        assert!(draw(&about, Language::German, 3).unwrap().len() < 100_000);
    }
}

#[test]
fn a_new_edition_of_your_mix_moves_its_spines_and_keeps_its_colours() {
    let about = your_mix(2);
    let one = svg(&about, Language::English, 4).unwrap();
    let other = svg(&about, Language::English, 5).unwrap();
    assert_ne!(one, other);
    for (n, colour) in palette(2).iter().enumerate().filter(|(n, _)| *n != BAND) {
        assert!(
            one.contains(&colour.hex()) && other.contains(&colour.hex()),
            "{n}"
        );
    }
    // A slot the engine does not give still has a cover.
    assert!(draw(&your_mix(9), Language::English, 0).is_ok());
}

#[test]
fn your_mixes_can_be_told_apart_by_colour() {
    for one in 1..=5 {
        for other in one + 1..=5 {
            let (a, b) = (
                ground(&your_mix(one)).unwrap(),
                ground(&your_mix(other)).unwrap(),
            );
            for seed_a in SEEDS {
                for seed_b in SEEDS {
                    let distance = distance(a.shade(seed_a), b.shade(seed_b));
                    assert!(distance >= 0.1, "{one}, {other}: {distance:.3}");
                }
            }
        }
    }
}

#[test]
fn never_heard_is_a_record_coming_out_of_its_sleeve_under_its_word() {
    for (language, word) in [(Language::English, "NEW"), (Language::German, "NEU")] {
        for seed in SEEDS {
            let png = draw(&NEVER_HEARD, language, seed).unwrap();
            assert!(png.len() < 100_000, "{} bytes", png.len());
            let image = Pixmap::decode_png(&png).unwrap();
            let ground = ground(&NEVER_HEARD).unwrap().shade(seed);
            let (_, top, _, bottom) = word_box(&image, ground.ink());
            // The word above the record, with calm ground around it.
            assert!(bottom < RECORD_TOP - 60, "{word}: {top} to {bottom}");
            for at in 0..SIDE {
                assert_eq!(pixel(&image, at, 30), ground);
                assert_eq!(pixel(&image, at, RECORD_TOP - 70), ground);
            }
            // The record's label in the middle at the bottom.
            assert_eq!(pixel(&image, SIDE / 2, SIDE - 5), LABEL);
            assert_eq!(pixel(&image, 30, SIDE - 5), ground);
        }
    }
    let svg = |seed| svg(&NEVER_HEARD, Language::English, seed).unwrap();
    assert_ne!(svg(0), svg(1));
}

fn around(name: &str) -> About {
    About::AroundArtist {
        artist: starr_mix::Name(name.to_owned()),
        plays: 120,
        beside: 9,
    }
}

/// Invented names: short, of two words, long, of one long word, with
/// accents, and in other scripts.
const NAMES: [&str; 15] = [
    "Nova",
    "Placeholder Orchestra",
    "The Placeholder Orchestra",
    "Ensemble of Very Many Invented Placeholder Words Indeed",
    "Placeholderband",
    "Émile Ångström",
    "Straßenband",
    "Łona Świt",
    "Ķirsis Ģeņģeris",
    "Žluťoučký Kůň",
    "Ağaç",
    "Salt & Pepper",
    "Supercalifragilisticexpialidociousband",
    "東京プレースホルダー",
    "Ωμέγα Πλασέμπο",
];

#[test]
fn an_artists_name_is_printed_large_on_one_line_or_two() {
    let of = |name| lettering(name, Language::English).unwrap();
    let lines = |name| of(name).lines;
    assert_eq!(
        of("Nova"),
        Lettering {
            lines: vec!["NOVA".into()],
            size: ONE_LINE
        }
    );
    assert_eq!(lines("Placeholder Orchestra"), ["PLACEHOLDER", "ORCHESTRA"]);
    // Too long for two lines: the initials.
    assert_eq!(lines("The Placeholder Orchestra"), ["TPO"]);
    assert_eq!(
        lines("Ensemble of Very Many Invented Placeholder Words Indeed"),
        ["EOVMIPWI"]
    );
    // One long word: broken with a hyphen.
    let band = lines("Placeholderband");
    assert_eq!(band.len(), 2);
    assert!(band[0].ends_with('-'), "{band:?}");
    assert_eq!(band.concat().replace('-', ""), "PLACEHOLDERBAND");
    assert_eq!(lines("Émile  Ångström").join(" "), "ÉMILE ÅNGSTRÖM");
    // Two lines between words where they are larger than one.
    assert_eq!(lines("Salt & Pepper").join(" "), "SALT & PEPPER");
    assert_eq!(lines("Salt & Pepper").len(), 2);
    // Letters of Central and Eastern Europe are printed as they are.
    assert_eq!(lines("Łona Świt").join(" "), "ŁONA ŚWIT");
    assert_eq!(lines("Žluťoučký Kůň").join(" "), "ŽLUŤOUČKÝ KŮŇ");
    // A word that fits on one line is not broken.
    assert_eq!(lines("Straßenband"), ["STRASSENBAND"]);
    // Too long even on two lines, and other scripts: a fixed word.
    for name in [
        "Supercalifragilisticexpialidociousband",
        "東京プレースホルダー",
        "Ωμέγα Πλασέμπο",
    ] {
        assert_eq!(lines(name), ["ARTIST"], "{name}");
        assert_eq!(
            lettering(name, Language::German).unwrap().lines,
            ["KÜNSTLER"]
        );
    }
    for name in NAMES {
        let size = of(name).size;
        assert!((MIN_TYPE..=ONE_LINE).contains(&size), "{name}: {size}");
    }
}

/// The box around the lettering: all paper-coloured pixels above the
/// halftone.
fn lettering_box(image: &Pixmap, paper: Colour) -> (u32, u32, u32, u32) {
    let mut found = (SIDE, SIDE, 0, 0);
    for y in 0..HALFTONE_TOP {
        for x in 0..SIDE {
            if pixel(image, x, y) == paper {
                found = (
                    found.0.min(x),
                    found.1.min(y),
                    found.2.max(x),
                    found.3.max(y),
                );
            }
        }
    }
    found
}

#[test]
fn every_name_keeps_the_margin_above_the_halftone() {
    for language in Language::ALL {
        for name in NAMES {
            let about = around(name);
            let png = draw(&about, language, 0).unwrap();
            assert!(png.len() < 100_000, "{name}: {} bytes", png.len());
            let image = Pixmap::decode_png(&png).unwrap();
            let (left, top, right, bottom) = lettering_box(&image, PAPER);
            assert!(
                left >= MARGIN && right < SIDE - MARGIN,
                "{name}: {left} to {right}"
            );
            assert!(
                top >= MARGIN && bottom < HALFTONE_TOP - 20,
                "{name}: {top} to {bottom}"
            );
            assert!(
                left.abs_diff(SIDE - right) <= 40,
                "{name}: {left} to {right}"
            );
            // Capitals as high as the smallest type makes them.
            assert!(
                bottom - top >= MIN_TYPE * CAPITALS / 1000 - 2,
                "{name}: {top} to {bottom}"
            );
        }
    }
}

#[test]
fn the_typeface_has_what_names_in_european_languages_need() {
    let western = "ÀÁÂÃÄÅÆÇÈÉÊËÌÍÎÏÐÑÒÓÔÕÖØÙÚÛÜÝÞŒ0123456789&'’!?.,-+/:()";
    // From Irish to Turkish: what the first line does not have.
    let others = "ĀĂĄĆĊČĎĐĒĖĘĚĞĠĢĦĨĪĮİĲĶĹĻĽŁŃŅŇŊŌŐŔŖŘŚŞŠŤŨŪŬŮŰŲŴŶŸŹŻŽȘȚẀẂẄẞỲ";
    for c in western.chars().chain(others.chars()) {
        assert!(fitting(&c.to_string()).unwrap().is_some(), "{c}");
    }
    assert_eq!(fitting("東").unwrap(), None);
    assert_eq!(fitting("").unwrap(), None);
    // Accents written apart from their letters (as macOS tags often have
    // them) come out as the letter that has them.
    assert_eq!(fitting("E\u{301}").unwrap(), fitting("\u{c9}").unwrap());
    assert_eq!(fitting("S\u{30c}").unwrap(), fitting("\u{160}").unwrap());
    let apart = lettering("E\u{301}mile Nova", Language::English).unwrap();
    assert_eq!(apart.lines.join(" "), "E\u{301}MILE NOVA");
}

#[test]
fn a_name_cannot_break_the_picture() {
    for name in [
        "<b>Band</b>",
        "Band \"Quoted\" & 'Co'",
        "]]><svg>",
        "Band\u{1}",
    ] {
        let svg = svg(&around(name), Language::English, 0).unwrap();
        let tree = layout(&svg).unwrap();
        // One text for each line, and nothing else but shapes.
        let texts = tree
            .root()
            .children()
            .iter()
            .filter(|node| matches!(node, Node::Text(_)))
            .count();
        let lines = lettering(name, Language::English).unwrap().lines;
        assert_eq!(texts, lines.len(), "{name}");
        for line in &lines {
            assert!(
                svg.contains(&format!(">{}</text>", escaped(line))),
                "{name}"
            );
        }
    }
    // A control character cannot be written: the fixed word instead.
    assert_eq!(
        lettering("Band\u{1}", Language::English).unwrap().lines,
        ["ARTIST"]
    );
    assert_eq!(escaped("<&\"'>"), "&lt;&amp;&quot;&apos;&gt;");
}

#[test]
fn the_print_is_ultramarine_fading_into_paper_at_the_bottom() {
    for seed in SEEDS {
        let ground = PRINT.shade(seed);
        let image = image(&around("Nova"), Language::English, seed);
        let paper_in = |y: u32| (0..SIDE).filter(|x| pixel(&image, *x, y) == PAPER).count();
        // Calm ink at the top, more and more paper towards the bottom.
        for x in 0..SIDE {
            assert_eq!(pixel(&image, x, 30), ground);
        }
        assert!(
            paper_in(HALFTONE_TOP + 18) < 200,
            "{}",
            paper_in(HALFTONE_TOP + 18)
        );
        assert!(paper_in(SIDE - 10) > 600, "{}", paper_in(SIDE - 10));
        // The last row leaves no speck of ink in the corners.
        for x in (0..20).chain(SIDE - 20..SIDE) {
            assert_eq!(pixel(&image, x, SIDE - 1), PAPER, "seed {seed}, {x}");
        }
        // Shades of the ink keep the name readable and stand out of apps.
        assert!(contrast(ground, PAPER) >= 4.5);
        for app in [Colour(0x0B, 0x0F, 0x15), Colour(0xFF, 0xFF, 0xFF)] {
            assert!(distance(ground, app) >= 0.15);
        }
    }
    // Every edition shifts the screen.
    let svg = |seed| svg(&around("Nova"), Language::English, seed).unwrap();
    assert_ne!(svg(0), svg(1));
}

#[test]
fn around_an_artist_has_a_colour_of_its_own() {
    let ink = |seed| PRINT.shade(seed);
    for other in every_cover()
        .iter()
        .filter(|about| ground(about).unwrap() != PRINT)
    {
        let other = ground(other).unwrap();
        for a in SEEDS {
            for b in SEEDS {
                let distance = distance(ink(a), other.shade(b));
                assert!(distance >= 0.1, "{other:?}: {distance:.3}");
            }
        }
    }
    // Blue, not purple: more green than red.
    const { assert!(PRINT.1 > PRINT.0 && PRINT.2 > PRINT.1) };
}

#[test]
fn an_occasion_has_contour_lines_over_its_word() {
    const { assert!(contours::TYPE >= MIN_TYPE) };
    for (occasion, english, german) in [
        (Occasion::WindDown, "CALM", "RUHE"),
        (Occasion::Party, "PARTY", "PARTY"),
        (Occasion::Sport, "SPORT", "SPORT"),
    ] {
        let about = for_an(occasion);
        assert_eq!(word(&about, Language::English).unwrap(), english);
        assert_eq!(word(&about, Language::German).unwrap(), german);
        for seed in 0..12 {
            let png = draw(&about, Language::German, seed).unwrap();
            assert!(png.len() < 120_000, "{} bytes", png.len());
            let image = Pixmap::decode_png(&png).unwrap();
            let ground = ground(&about).unwrap().shade(seed);
            // A calm band around the word.
            let (_, top, _, bottom) = word_box(&image, ground.ink());
            assert!(
                top >= contours::MAP + 40 && bottom < SIDE - MARGIN,
                "{german}: {top} to {bottom}"
            );
            for at in 0..SIDE {
                assert_eq!(pixel(&image, at, contours::MAP + 20), ground);
                assert_eq!(pixel(&image, at, SIDE - 20), ground);
            }
            // Lines all over the map, but more ground than lines.
            for part in 0..4 {
                let rows = (part * contours::MAP / 4)..((part + 1) * contours::MAP / 4);
                let of_lines = rows
                    .flat_map(|y| (0..SIDE).map(move |x| (x, y)))
                    .filter(|(x, y)| pixel(&image, *x, *y) != ground)
                    .count();
                let share = of_lines * 100 / (SIDE * contours::MAP / 4) as usize;
                assert!((3..=50).contains(&share), "{german}, {seed}: {share} %");
            }
        }
        let svg = |seed| svg(&about, Language::English, seed).unwrap();
        // The same shade, another map.
        assert_ne!(svg(0), svg(3));
        assert_eq!(svg(3), svg(3));
    }
}

/// From each other clearly, and from the mixes a member always has. A month
/// they played a lot may come close; its cover is a board without a map.
#[test]
fn occasions_can_be_told_apart_by_colour() {
    let shades = |about: &About| {
        let ground = ground(about).unwrap();
        SEEDS.map(move |seed| ground.shade(seed))
    };
    let apart = |one: &About, other: &About, least: f64| {
        for a in shades(one) {
            for b in shades(other) {
                let distance = distance(a, b);
                assert!(distance >= least, "{one:?}, {other:?}: {distance:.3}");
            }
        }
    };
    let occasions = OCCASIONS.map(for_an);
    for (n, one) in occasions.iter().enumerate() {
        for other in &occasions[n + 1..] {
            apart(one, other, 0.1);
        }
        for other in PARTS.map(|part| your_day(Weekday::Fri, part)) {
            apart(one, &other, 0.08);
        }
        for other in your_mixes().chain([ON_REPEAT_MIX, NEVER_HEARD, around("Nova")]) {
            apart(one, &other, 0.08);
        }
    }
}

/// Writes the covers for an occasion as PNGs, to look at them:
/// `COVERS=<dir> cargo test -p starr-worker --lib occasion_sheet -- --ignored`
#[test]
#[ignore = "writes files to look at"]
fn occasion_sheet() {
    let dir = std::path::PathBuf::from(std::env::var("COVERS").unwrap());
    for occasion in OCCASIONS {
        for language in Language::ALL {
            for seed in 0..6 {
                let png = draw(&for_an(occasion), language, seed).unwrap();
                let name = starr_mix::Family::Occasion(occasion).as_str();
                let file = format!("{name}-{}-{seed}.png", language.code());
                std::fs::write(dir.join(file), png).unwrap();
            }
        }
    }
}
