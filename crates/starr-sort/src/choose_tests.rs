use super::*;
use crate::tags::{FileFacts, Format, Sound, Tags};
use crate::testing::{Random, SIX, album, edition, id, length};

/// A file as it comes, without tags.
fn bare(path: &str, title: &str) -> AudioFile {
    AudioFile {
        path: path.to_owned(),
        facts: FileFacts {
            format: Format::Flac,
            sound: Sound {
                length_ms: length(title),
                sample_rate: Some(44_100),
                bit_depth: Some(16),
                channels: Some(2),
            },
            tags: Tags::default(),
            cover: None,
            whole: true,
            bitrate: None,
        },
    }
}

fn choose(
    files: &[AudioFile],
    album: &Album,
    preferred: Option<Uuid>,
    chosen: Option<Uuid>,
) -> Choice {
    let wishes = Wishes {
        chosen,
        ..Wishes::default()
    };
    super::choose(files, album, preferred, &wishes)
}

fn wished(files: &[AudioFile], editions: Vec<Edition>, wishes: &Wishes) -> Choice {
    super::choose(files, &album(editions), None, wishes)
}

/// `01 - Title.flac` and so on.
fn named(titles: &[&str]) -> Vec<AudioFile> {
    (1..)
        .zip(titles)
        .map(|(n, title)| bare(&format!("{n:02} - {title}.flac"), title))
        .collect()
}

fn fit(files: &[AudioFile], editions: Vec<Edition>) -> Fit {
    match choose(files, &album(editions), None, None) {
        Choice::Fits(fit) => fit,
        other => panic!("{other:?}"),
    }
}

fn unclear(files: &[AudioFile], editions: Vec<Edition>) -> Unclear {
    match choose(files, &album(editions), None, None) {
        Choice::Unclear { reason, .. } => reason,
        other => panic!("{other:?}"),
    }
}

fn straight(n: usize) -> Vec<(usize, usize)> {
    (0..n).map(|i| (i, i)).collect()
}

#[test]
fn a_whole_album_fits() {
    let fit = fit(&named(SIX), vec![edition(1, &[SIX])]);
    assert_eq!(fit.tracks, straight(6));
    assert_eq!((fit.release, fit.sure), (id(1), Sure::Titles));
    assert!(fit.missing.is_empty() && fit.spare.is_empty());
}

/// Another edition may fit better: the likeliest known one is taken, and it
/// is said that not all were known.
#[test]
fn a_part_of_the_editions_is_enough() {
    let mut album = album(vec![edition(1, &[SIX])]);
    album.complete = false;
    let mut files = named(SIX);
    let found = |files: &[AudioFile], chosen| match choose(files, &album, None, chosen) {
        Choice::Fits(fit) => (fit.sure, fit.decisions),
        other => panic!("{other:?}"),
    };
    let decision = Decision::Edition {
        rivals: Vec::new(),
        all_known: false,
    };
    assert_eq!(found(&files, None), (Sure::Titles, vec![decision]));
    assert_eq!(found(&files, Some(id(1))), (Sure::Chosen, Vec::new()));
    let tracks = album.editions[0].discs[0].iter();
    for (file, track) in files.iter_mut().zip(tracks) {
        file.facts.tags.recording = Some(track.recording.to_string());
    }
    // The IDs say which one it is.
    assert_eq!(found(&files, None), (Sure::Ids, Vec::new()));
}

#[test]
fn one_track_less_is_incomplete() {
    let mut files = named(SIX);
    files.remove(2);
    let fit = fit(&files, vec![edition(1, &[SIX])]);
    assert_eq!(fit.missing, [2]);
    assert_eq!(fit.tracks.len(), 5);
}

/// The edition is whole without the rest, which is set aside.
#[test]
fn one_track_more_stays_behind() {
    let mut files = named(SIX);
    files.push(bare("07 - Bonus.flac", "Bonus"));
    let found = fit(&files, vec![edition(1, &[SIX])]);
    assert_eq!((found.tracks, found.missing), (straight(6), Vec::new()));
    let left = vec!["07 - Bonus.flac".to_owned()];
    assert_eq!(found.decisions, [Decision::FilesLeft { left }]);
}

/// However many are left over, if the edition is whole; else at least three
/// quarters of the files have to fit.
#[test]
fn how_many_files_have_to_fit() {
    const TWELVE: &[&str] = &[
        "One",
        "Second",
        "Third Man",
        "Fourth",
        "Five Alive",
        "Sixth",
        "Seven",
        "Ocho",
        "Nine Lives",
        "Tenth",
        "Eleven",
        "Dozen",
    ];
    const OTHERS: &[&str] = &[
        "Else", "Other", "Nothing", "Of It", "Belongs", "Here", "Now",
    ];
    let with_others = |tracks: usize, others: usize| {
        let mut files = named(&TWELVE[..tracks]);
        let others = (20..).zip(&OTHERS[..others]);
        files.extend(others.map(|(n, title)| bare(&format!("{n} - {title}.flac"), title)));
        files
    };
    let twelve = || vec![edition(1, &[TWELVE])];
    // Nine of twelve files are just enough, eight of eleven are not.
    let enough = fit(&with_others(9, 3), twelve());
    assert_eq!((enough.tracks.len(), enough.missing.len()), (9, 3));
    assert_eq!(unclear(&with_others(8, 3), twelve()), Unclear::NotAllFit);
    // Whole with seven strangers beside it.
    let whole = fit(&with_others(6, 7), vec![edition(1, &[&TWELVE[..6]])]);
    assert_eq!((whole.tracks.len(), whole.missing.len()), (6, 0));
}

/// The number of tracks decides between the plain and the longer edition.
#[test]
fn the_edition_with_all_files_and_the_fewest_gaps() {
    let long = [
        "One",
        "Second",
        "Third Man",
        "Fourth",
        "Five Alive",
        "Sixth",
        "Bonus",
    ];
    let both = || vec![edition(2, &[&long]), edition(1, &[SIX])];
    assert_eq!(fit(&named(SIX), both()).release, id(1));
    assert_eq!(fit(&named(&long), both()).release, id(2));
    assert_eq!(fit(&named(&long[..5]), both()).release, id(1));
}

/// Same songs: a fixed order, not a question.
#[test]
fn editions_with_the_same_tracks() {
    let mut late = edition(1, &[SIX]);
    late.date = Some("2010-01-01".parse().unwrap());
    let mut vague = edition(2, &[SIX]);
    vague.date = Some("2001".parse().unwrap());
    let early = edition(3, &[SIX]);
    let mut bootleg = edition(4, &[SIX]);
    (bootleg.date, bootleg.official) = (Some("1990-01-01".parse().unwrap()), false);
    let vinyl = edition(5, &[&SIX[..3], &SIX[3..]]);
    let editions = vec![late, vague, early, bootleg, vinyl];
    assert_eq!(fit(&named(SIX), editions.clone()).release, id(3));
    // The one already in the folder wins.
    let choice = choose(&named(SIX), &album(editions), Some(id(5)), None);
    assert!(matches!(choice, Choice::Fits(fit) if fit.release == id(5)));
}

/// Half an album that several different editions begin with: official before
/// earliest, and the same whatever order they come in.
#[test]
fn different_editions_that_fit_equally_well() {
    let ending = |number: u128, last: &str, date: &str, official| {
        let titles = ["One", "Second", "Third Man", "Fourth", "Five Alive", last];
        let mut edition = edition(number, &[&titles]);
        edition.discs[0][5].recording = id(70 + number);
        (edition.date, edition.official) = (Some(date.parse().unwrap()), official);
        edition
    };
    let mut editions = vec![
        ending(1, "Late", "2017-05-05", true),
        ending(2, "Bootleg", "1980", false),
        ending(3, "Early", "1999-03-01", true),
        ending(4, "Middle", "2001", true),
    ];
    let files = named(&SIX[..4]);
    let mut backwards = files.clone();
    backwards.reverse();
    for _ in 0..editions.len() {
        editions.rotate_left(1);
        for files in [&files, &backwards] {
            let found = fit(files, editions.clone());
            assert_eq!(found.release, id(3));
            let [Decision::Edition { rivals, all_known }] = &found.decisions[..] else {
                panic!("{:?}", found.decisions);
            };
            let named: Vec<_> = rivals.iter().map(|rival| rival.release).collect();
            assert_eq!((named, *all_known), (vec![id(4), id(1), id(2)], true));
            assert_eq!((rivals[0].tracks, rivals[0].fit), (6, 4));
        }
    }
    for release in [1, 2] {
        for choice in [
            choose(&files, &album(editions.clone()), Some(id(release)), None),
            choose(&files, &album(editions.clone()), None, Some(id(release))),
        ] {
            assert!(matches!(choice, Choice::Fits(fit) if fit.release == id(release)));
        }
    }
}

/// What the admin chose for an earlier delivery decides between editions,
/// also against the one in the music folder. It does not make files fit that
/// do not.
#[test]
fn an_edition_chosen_earlier_outranks_the_rules() {
    let more = ["Bonus", "Extra", "More"];
    let long: Vec<&str> = SIX.iter().copied().chain(more).collect();
    let both = || vec![edition(1, &[SIX]), edition(2, &[&long])];
    let wishes = Wishes {
        wanted: Some(id(2)),
        ..Wishes::default()
    };
    let found = super::choose(&named(SIX), &album(both()), Some(id(1)), &wishes);
    let Choice::Fits(found) = found else {
        panic!("{found:?}");
    };
    assert_eq!((found.release, found.missing.len()), (id(2), 3));
    assert_eq!(found.decisions, [Decision::AsChosen]);
    // Of six files that are this album, two are of that edition.
    let mut other = edition(2, &[&["One", "Second", "New", "Newer", "Newest", "Last"]]);
    for track in &mut other.discs[0][2..] {
        track.recording = id(track.recording.as_u128() + 500);
    }
    let found = wished(&named(SIX), vec![edition(1, &[SIX]), other], &wishes);
    let reason = Unclear::NotAllFit;
    assert!(
        matches!(found, Choice::Unclear { reason: found, .. } if found == reason),
        "{found:?}"
    );
    // No edition of this album is no word at all.
    let found = wished(&named(SIX), vec![edition(1, &[SIX])], &wishes);
    assert!(matches!(found, Choice::Fits(_)), "{found:?}");
}

const FIRST: &[&str] = &["Sunrise", "Church", "Trouble", "Broken"];
const SECOND: &[&str] = &["Guns", "Orphans", "Eko", "Cry"];

#[test]
fn two_discs_however_they_are_laid_out() {
    let layouts: [fn(usize, usize, &str) -> String; 6] = [
        |disc, n, title| format!("CD{disc}/{n:02} - {title}.flac"),
        |disc, n, title| format!("{disc}-{n:02} {title}.flac"),
        |disc, n, title| format!("{disc}{n:02} - {title}.flac"),
        |disc, n, title| format!("{:02} - {title}.flac", (disc - 1) * 4 + n),
        // Both discs count from one, in one folder.
        |_, n, title| format!("{n:02} - {title}.flac"),
        |disc, n, _| format!("Disc {disc}/{n:02}.flac"),
    ];
    for (at, layout) in layouts.iter().enumerate() {
        let files: Vec<AudioFile> = [(1, FIRST), (2, SECOND)]
            .iter()
            .flat_map(|&(disc, titles)| {
                (1..)
                    .zip(titles)
                    .map(move |(n, title)| bare(&layout(disc, n, title), title))
            })
            .collect();
        let fit = fit(&files, vec![edition(1, &[FIRST, SECOND])]);
        assert_eq!(fit.tracks, straight(8), "layout {at}");
    }
}

/// `01.flac` and so on: numbers and lengths are enough if they are those of
/// one edition only; lengths alone never are.
#[test]
fn files_without_any_title() {
    let files: Vec<AudioFile> = (1..)
        .zip(SIX)
        .map(|(n, title)| bare(&format!("{n:02}.flac"), title))
        .collect();
    let editions = || vec![edition(1, &[SIX])];
    let all = fit(&files, editions());
    assert_eq!((all.sure, all.tracks), (Sure::Numbers, straight(6)));
    assert_eq!(all.decisions, [Decision::ByNumber]);
    let some = fit(&files[..4], editions());
    assert_eq!((some.sure, some.tracks), (Sure::Numbers, straight(4)));
    assert_eq!(unclear(&files[..2], editions()), Unclear::TooLittle);
    // Another one that begins the same way.
    let begins = ["One", "Second", "Third Man", "Fourth", "Else"];
    let mut second = edition(2, &[&begins]);
    second.discs[0][4].recording = id(77);
    let both = || vec![edition(1, &[SIX]), second.clone()];
    assert_eq!(unclear(&files[..4], both()), Unclear::TooLittle);
    // All six are one of them only.
    assert_eq!(fit(&files, both()).release, id(1));
    // Not all editions are known, so nobody knows whether it is one only.
    let mut part = album(editions());
    part.complete = false;
    assert!(!matches!(
        choose(&files[..4], &part, None, None),
        Choice::Fits(_)
    ));

    let unnumbered: Vec<AudioFile> = files
        .iter()
        .zip(["Track", "track", "x", "y", "z", "w"])
        .map(|(file, name)| AudioFile {
            path: format!("{name}.flac"),
            facts: file.facts.clone(),
        })
        .collect();
    assert!(!matches!(
        choose(&unnumbered, &album(editions()), None, None),
        Choice::Fits(_)
    ));

    let mut silent = edition(1, &[SIX]);
    for track in &mut silent.discs[0] {
        track.length_ms = None;
    }
    assert_eq!(unclear(&files, vec![silent.clone()]), Unclear::TooLittle);
    // Unless the admin says which edition it is.
    let choice = choose(&files, &album(vec![silent]), None, Some(id(1)));
    assert!(matches!(choice, Choice::Fits(fit) if fit.sure == Sure::Chosen));
}

/// Names and numbers say one thing, lengths another.
#[test]
fn titles_beat_lengths() {
    let mut edition = edition(1, &[SIX]);
    edition.discs[0][0].length_ms = Some(200_000);
    edition.discs[0][1].length_ms = Some(203_000);
    let mut files = named(SIX);
    files[0].facts.sound.length_ms = 203_000;
    files[1].facts.sound.length_ms = 200_000;
    assert_eq!(fit(&files, vec![edition]).tracks, straight(6));
}

#[test]
fn another_album() {
    let mut files = named(&["Else", "Other", "Nothing", "Of It", "Belongs", "Here"]);
    files[0].facts.tags.album = Some("Another Album".to_owned());
    let choice = choose(&files, &album(vec![edition(1, &[SIX])]), None, None);
    let Choice::WrongAlbum { album: name, .. } = choice else {
        panic!("{choice:?}");
    };
    assert_eq!(name.as_deref(), Some("Another Album"));
}

/// `audio_1x.flac` and the like, as long as the tracks or not: they say
/// nothing, so nothing says that they are another album.
#[test]
fn names_that_say_nothing_are_no_other_album() {
    let six = || vec![edition(1, &[SIX])];
    let names: [fn(usize) -> String; 6] = [
        |n| format!("audio_{n}x.flac"),
        |n| format!("{n:02} - Unknown.flac"),
        |n| format!("f{n}a81c.mp3"),
        |n| format!("{}.ogg", 1000 + n),
        |n| format!("Side {}.flac", ["a", "b", "c", "d", "e", "f"][n]),
        |n| format!("CD1/New Recording {n}.wav"),
    ];
    for name in names {
        for other in [0, 60_000] {
            let mut files: Vec<AudioFile> = (0..6).map(|n| bare(&name(n), SIX[n])).collect();
            for file in &mut files {
                file.facts.sound.length_ms += other;
            }
            let reason = unclear(&files, six());
            assert_eq!(reason, Unclear::TooLittle, "{} {other}", files[0].path);
            // Tags that name another album do say so.
            for file in &mut files {
                file.facts.tags.album = Some("Another Album".to_owned());
            }
            let choice = choose(&files, &album(six()), None, None);
            assert!(matches!(choice, Choice::WrongAlbum { .. }), "{choice:?}");
        }
    }
    // One file alone, or two sides of a record.
    for name in ["audio_1.flac", "01 - Unknown.flac", "download.mp3"] {
        let reason = unclear(&[bare(name, "One")], six());
        assert_eq!(reason, Unclear::TooLittle, "{name}");
    }
    let halves = |n| format!("{}_{n}.flac", if n < 3 { "left" } else { "right" });
    let files: Vec<AudioFile> = (0..6).map(|n| bare(&halves(n), SIX[n])).collect();
    assert_eq!(unclear(&files, six()), Unclear::TooLittle);
    // Another single, and another album in two formats.
    let choice = choose(&[bare("Else.flac", "Else")], &album(six()), None, None);
    assert!(matches!(choice, Choice::WrongAlbum { .. }), "{choice:?}");
    let other = ["Else", "Nothing", "Of It", "Belongs"];
    let twice: Vec<AudioFile> = [named(&other), named(&other)].concat();
    let choice = choose(&twice, &album(six()), None, None);
    assert!(matches!(choice, Choice::WrongAlbum { .. }), "{choice:?}");
    // Most of them have to say it.
    let mut files: Vec<AudioFile> = (0..6)
        .map(|n| bare(&format!("audio_{n}x.flac"), SIX[n]))
        .collect();
    files[0] = bare("Else.flac", "Else");
    assert_eq!(unclear(&files, six()), Unclear::NotAllFit);
}

#[test]
fn names_that_begin_with_the_artist() {
    let wanted = album(vec![edition(1, &[SIX])]);
    let artist = &wanted.artists[0].name;
    let files: Vec<AudioFile> = (1..)
        .zip(SIX)
        .map(|(n, title)| bare(&format!("{n:02}. {artist} - {title}.mp3"), title))
        .collect();
    let choice = choose(&files, &wanted, None, None);
    assert!(matches!(choice, Choice::Fits(_)), "{choice:?}");
}

/// `Artist - Title` on an album by many.
#[test]
fn names_that_begin_with_the_artist_of_the_track() {
    let mut wanted = album(vec![edition(1, &[SIX])]);
    let artists = ["Ann", "Ben", "Cleo", "Dan", "Eve", "Finn"];
    for (track, name) in wanted.editions[0].discs[0].iter_mut().zip(artists) {
        track.artists = vec![Credit {
            id: id(99),
            name: name.to_owned(),
            join: String::new(),
        }];
    }
    let files: Vec<AudioFile> = (1..)
        .zip(artists.iter().zip(SIX))
        .map(|(n, (artist, title))| bare(&format!("{n:02}. {artist} - {title}.mp3"), title))
        .collect();
    let choice = choose(&files, &wanted, None, None);
    assert!(matches!(choice, Choice::Fits(_)), "{choice:?}");
}

/// Many albums are called `Live`.
#[test]
fn an_album_of_that_name_by_somebody_else_is_another() {
    let wanted = album(vec![edition(1, &[SIX])]);
    let mut files = named(&["Eins", "Zwei", "Drei", "Vier", "Lebendig", "Sechs"]);
    for file in &mut files {
        file.facts.tags.album = Some(wanted.title.clone());
        file.facts.tags.artist = Some("Nobody Of Them".to_owned());
    }
    let choice = choose(&files, &wanted, None, None);
    assert!(matches!(choice, Choice::WrongAlbum { .. }), "{choice:?}");
}

/// The tags name the very album, its titles are in another language.
#[test]
fn other_titles_of_this_album_are_asked_about() {
    let wanted = album(vec![edition(1, &[SIX])]);
    let mut files = named(&["Eins", "Zwei", "Drei", "Vier", "Lebendig", "Sechs"]);
    for file in &mut files {
        file.facts.tags.album = Some(wanted.title.clone());
        file.facts.tags.album_artist = Some(wanted.artists[0].name.clone());
    }
    assert_eq!(unclear(&files, wanted.editions), Unclear::NotAllFit);
}

/// Also without a number in its name.
#[test]
fn a_file_much_too_short_is_not_just_left_out() {
    let mut files: Vec<_> = SIX.iter().map(|t| bare(&format!("{t}.flac"), t)).collect();
    files[2].facts.sound.length_ms /= 2;
    let six = || vec![edition(1, &[SIX])];
    assert_eq!(unclear(&files, six()), Unclear::OtherLength);
    // The right one came too.
    files.push(bare("03 - Third Man.flac", "Third Man"));
    let found = fit(&files, six());
    assert_eq!((found.missing, found.spare), (Vec::new(), vec![2]));
}

/// The same titles, but each of another length: a live album.
#[test]
fn the_same_songs_live() {
    let mut files = named(SIX);
    for file in &mut files {
        file.facts.sound.length_ms += 60_000;
    }
    assert_eq!(
        unclear(&files, vec![edition(1, &[SIX])]),
        Unclear::OtherLength
    );
}

#[test]
fn ids_decide_whatever_the_names_say() {
    let mut files: Vec<AudioFile> = SIX.iter().map(|t| bare(&format!("{t}x.flac"), t)).collect();
    for (at, file) in files.iter_mut().enumerate() {
        file.facts.tags.recording = Some(id(1001 + at as u128).to_string());
    }
    files.reverse();
    let expected: Vec<_> = (0..6).map(|i| (5 - i, i)).collect();
    let mut found = fit(&files, vec![edition(1, &[SIX]), edition(2, &[SIX])]);
    assert_eq!((found.sure, &found.tracks), (Sure::Ids, &expected));
    assert_eq!(found.release, id(1));
    // And the release ID says which of two equal editions it is.
    for file in &mut files {
        file.facts.tags.release = Some(id(2).to_string());
    }
    found = fit(&files, vec![edition(1, &[SIX]), edition(2, &[SIX])]);
    assert_eq!(found.release, id(2));
}

fn sounding(mut file: AudioFile, format: Format, depth: Option<u8>, bitrate: u32) -> AudioFile {
    file.facts.format = format;
    file.facts.sound.bit_depth = depth;
    file.facts.bitrate = Some(bitrate);
    file.path = format!("{bitrate}/{}", file.path);
    file
}

#[test]
fn a_track_that_came_twice() {
    // Named otherwise.
    let mut files = named(SIX);
    files.push(bare("06 - Sixth (Album Version).flac", "Sixth"));
    let found = fit(&files, vec![edition(1, &[SIX])]);
    assert_eq!(found.spare.len(), 1);
    // The whole album in several formats: as the admin wants it.
    let formats = [
        (Format::Mp3, None, 128),
        (Format::Flac, Some(16), 900),
        (Format::Mp3, None, 320),
        (Format::Flac, Some(24), 2_800),
    ];
    let mut files = Vec::new();
    for (format, depth, rate) in formats {
        let copy = named(SIX).into_iter();
        files.extend(copy.map(|file| sounding(file, format, depth, rate)));
    }
    for (quality, best) in [
        (Quality::Best, 3),
        (Quality::Lossless, 3),
        (Quality::Compact, 2),
    ] {
        let wishes = Wishes {
            quality,
            ..Wishes::default()
        };
        let found = wished(&files, vec![edition(1, &[SIX])], &wishes);
        let Choice::Fits(found) = found else {
            panic!("{found:?}");
        };
        let expected: Vec<_> = (0..6).map(|n| (best * 6 + n, n)).collect();
        assert_eq!((found.tracks, found.spare.len()), (expected, 18));
        let [Decision::SameTrack { tracks }] = &found.decisions[..] else {
            panic!("{:?}", found.decisions);
        };
        assert_eq!((tracks.len(), tracks[0].left.len()), (6, 3));
        assert_eq!(tracks[0].taken, files[best * 6].path);
    }
    // The right length comes first, however good the other one is.
    files.truncate(12);
    files[6 + 2].facts.sound.length_ms += 8_000;
    files[6 + 3].facts.sound.length_ms += 60_000;
    let found = fit(&files, vec![edition(1, &[SIX])]);
    let taken: Vec<usize> = found.tracks.iter().map(|&(file, _)| file).collect();
    assert_eq!(taken, [6, 7, 2, 3, 10, 11]);
    // With only large ones, the smaller of them saves the space.
    let one = || bare("01 - One.flac", "One");
    let files = [
        sounding(one(), Format::Flac, Some(24), 2_800),
        sounding(one(), Format::Flac, Some(16), 900),
    ];
    let wishes = Wishes {
        quality: Quality::Compact,
        ..Wishes::default()
    };
    let found = wished(&files, vec![edition(1, &[&["One"]])], &wishes);
    assert!(matches!(found, Choice::Fits(fit) if fit.tracks == [(1, 0)]));
}

/// Two files of the same name can be two tracks as well.
#[test]
fn two_files_for_two_tracks_of_one_title() {
    let twice = ["Intro", "Song", "Intro"];
    let files = [bare("Intro.flac", "Intro"), bare("Intro.mp3", "Intro")];
    let choice = choose(&files, &album(vec![edition(1, &[&twice])]), None, None);
    assert!(!matches!(choice, Choice::Fits(_)), "{choice:?}");
}

#[test]
fn nothing_to_compare_with() {
    assert_eq!(unclear(&named(SIX), Vec::new()), Unclear::NoEdition);
}

/// Any part of an album in any order: never a file at the wrong track.
#[test]
fn no_file_ever_lands_on_another_track() {
    let mut random = Random::new(11);
    let titles = [
        "Intro",
        "One",
        "One (Reprise)",
        "Two",
        "Intro II",
        "Three",
        "Outro",
        "Two",
    ];
    for _ in 0..2_000 {
        let mut wanted: Vec<usize> = (0..titles.len()).filter(|_| random.below(4) > 0).collect();
        for i in (1..wanted.len()).rev() {
            wanted.swap(i, random.below(i + 1));
        }
        let files: Vec<AudioFile> = wanted
            .iter()
            .map(|&at| {
                let title = titles[at];
                let name = match random.below(4) {
                    0 => format!("{title}.flac"),
                    1 => format!("{:02}.flac", at + 1),
                    _ => format!("{:02} - {title}.flac", at + 1),
                };
                // One name can stand for two files here; the path is only
                // reported.
                bare(&name, title)
            })
            .collect();
        if let Choice::Fits(fit) = choose(&files, &album(vec![edition(1, &[&titles])]), None, None)
        {
            for (file, track) in fit.tracks {
                assert_eq!(titles[wanted[file]], titles[track], "{files:?}");
            }
        }
    }
}

#[test]
fn another_version_of_the_album() {
    let titles: Vec<String> = SIX.iter().map(|t| format!("{t} (Instrumental)")).collect();
    let mut files = named(&titles.iter().map(String::as_str).collect::<Vec<_>>());
    for (file, title) in files.iter_mut().zip(SIX) {
        file.facts.sound.length_ms = length(title);
    }
    let choice = choose(&files, &album(vec![edition(1, &[SIX])]), None, None);
    assert!(matches!(choice, Choice::WrongAlbum { .. }), "{choice:?}");
    // One of them beside the real track is no spare copy of it.
    let mut mixed = named(SIX);
    mixed.push(files.remove(0));
    let found = fit(&mixed, vec![edition(1, &[SIX])]);
    assert_eq!((found.tracks, found.spare), (straight(6), Vec::new()));
    assert!(matches!(&found.decisions[..], [Decision::FilesLeft { left }] if left.len() == 1));
}

/// The files say themselves that they are another album.
#[test]
fn files_of_another_release_group() {
    let mut files = named(SIX);
    for file in &mut files {
        file.facts.tags.release_group = Some(id(4711).to_string());
    }
    let album = album(vec![edition(1, &[SIX])]);
    let choice = choose(&files, &album, None, None);
    assert!(
        matches!(choice, Choice::WrongAlbum { release_group, .. } if release_group == Some(id(4711)))
    );
    assert!(matches!(
        choose(&files, &album, None, Some(id(1))),
        Choice::Fits(_)
    ));
}

/// Another song at one position, as long as the one that should be there.
#[test]
fn one_song_that_is_another() {
    let mut files = named(SIX);
    files[4] = bare("05 - Regional Bonus.flac", "Five Alive");
    let found = fit(&files, vec![edition(1, &[SIX])]);
    assert_eq!((found.tracks.len(), found.missing), (5, vec![4]));
}

/// Stereo and mono on two discs: a disc that comes alone does not say which
/// it is.
#[test]
fn a_disc_that_could_be_either() {
    let files = named(SIX);
    let both = || edition(1, &[SIX, SIX]);
    assert!(!matches!(
        choose(&files, &album(vec![both()]), None, None),
        Choice::Fits(_)
    ));
    let mut second = files;
    for file in &mut second {
        file.path = format!("CD2/{}", file.path);
    }
    let found = fit(&second, vec![both()]);
    assert_eq!(found.tracks, (0..6).map(|n| (n, n + 6)).collect::<Vec<_>>());
}

/// Some formats do not say how long they should be: a file that was cut off
/// is only shorter.
#[test]
fn one_file_that_is_much_shorter() {
    let mut files = named(SIX);
    files[2].facts.sound.length_ms /= 2;
    let choice = choose(&files, &album(vec![edition(1, &[SIX])]), None, None);
    let Choice::Unclear {
        reason, lengths, ..
    } = choice
    else {
        panic!("{choice:?}");
    };
    assert_eq!(reason, Unclear::OtherLength);
    let cut = OtherLength {
        path: "03 - Third Man.flac".to_owned(),
        length_ms: length("Third Man") / 2,
        track_ms: length("Third Man"),
        track: "Third Man".to_owned(),
        recording: id(1003),
        whole: true,
    };
    assert_eq!(lengths, [cut]);
}

#[test]
fn a_live_album_need_not_say_so_in_every_title() {
    let titles: Vec<String> = SIX.iter().map(|t| format!("{t} (Live)")).collect();
    let mut files = named(&titles.iter().map(String::as_str).collect::<Vec<_>>());
    for (file, title) in files.iter_mut().zip(SIX) {
        file.facts.sound.length_ms = length(title);
    }
    let mut live = album(vec![edition(1, &[SIX])]);
    live.types.push("Live".to_owned());
    assert!(matches!(choose(&files, &live, None, None), Choice::Fits(_)));
}

/// The recording ID says which track it should be, not that all of it came:
/// some formats do not say how long they should be.
#[test]
fn an_id_does_not_excuse_a_file_that_is_cut_off() {
    let mut files = named(SIX);
    for (at, file) in files.iter_mut().enumerate() {
        file.facts.tags.recording = Some(id(1001 + at as u128).to_string());
    }
    files[2].facts.sound.length_ms /= 2;
    let editions = || vec![edition(1, &[SIX])];
    assert_eq!(unclear(&files, editions()), Unclear::OtherLength);
    // Nor does an edition that does not know its lengths.
    let mut vague = edition(2, &[SIX]);
    for track in &mut vague.discs[0] {
        track.length_ms = None;
    }
    let mut both = editions();
    both.push(vague.clone());
    assert_eq!(unclear(&files, both.clone()), Unclear::OtherLength);
    for track in &mut both[1].discs[0] {
        track.recording = id(track.recording.as_u128() + 50_000);
    }
    for file in &mut files {
        file.facts.tags.recording = None;
    }
    assert_eq!(unclear(&files, both), Unclear::OtherLength);
}

/// A tribute has the same titles, and lengths can be close.
#[test]
fn the_same_songs_by_somebody_else() {
    let tagged = |artist: &str, album: &str| {
        let mut files = named(SIX);
        for file in &mut files {
            file.facts.tags.album_artist = Some(artist.to_owned());
            file.facts.tags.album = Some(album.to_owned());
        }
        files
    };
    let choice =
        |files: &[AudioFile], chosen| choose(files, &album(vec![edition(1, &[SIX])]), None, chosen);
    for (artist, title) in [
        ("The Tribute Orchestra", "The Album"),
        ("The Band", "Something Else"),
        ("The Band Tribute Orchestra", "The Album"),
        ("The Band", "The Album (Instrumentals)"),
        ("The Band", "The Album (Karaoke Version)"),
        ("The Band", "The Album 2"),
    ] {
        let files = tagged(artist, title);
        let found = choice(&files, None);
        assert!(
            matches!(
                found,
                Choice::Unclear {
                    reason: Unclear::OtherNames,
                    ..
                }
            ),
            "{artist} {title}: {found:?}"
        );
        assert!(matches!(choice(&files, Some(id(1))), Choice::Fits(_)));
    }
    for (artist, title) in [
        ("the band", "The Album (Deluxe Edition)"),
        ("Band", "The Album [Disc 1]"),
        ("The Band feat. Somebody", "the album"),
    ] {
        let found = choice(&tagged(artist, title), None);
        assert!(matches!(found, Choice::Fits(_)), "{artist} {title}");
    }
    // One foreign file among good ones.
    for field in ["artist", "group"] {
        let mut files = tagged("The Band", "The Album");
        let tags = &mut files[4].facts.tags;
        match field {
            "artist" => tags.album_artist = Some("Somebody Else".to_owned()),
            _ => tags.release_group = Some(id(4711).to_string()),
        }
        let found = unclear(&files, vec![edition(1, &[SIX])]);
        assert_eq!(found, Unclear::OtherNames, "{field}");
    }
}

/// A title alone: neither number nor length says the same.
#[test]
fn a_title_alone_is_not_enough() {
    let mut vague = edition(1, &[SIX]);
    for track in &mut vague.discs[0] {
        track.length_ms = None;
    }
    let files: Vec<_> = SIX.iter().map(|t| bare(&format!("{t}.flac"), t)).collect();
    assert_eq!(unclear(&files, vec![vague]), Unclear::TooLittle);
}

/// Which of two editions the files are must not depend on which of them the
/// catalog knows better.
#[test]
fn an_edition_does_not_win_by_knowing_its_lengths() {
    let other = ["One", "Second", "Third Man", "Fourth", "Five Alive", "Else"];
    let mut vague = edition(2, &[&other]);
    for track in &mut vague.discs[0] {
        track.length_ms = None;
        track.recording = id(track.recording.as_u128() + 50_000);
    }
    let found = fit(&named(&SIX[..4]), vec![edition(1, &[SIX]), vague]);
    let rivals = match &found.decisions[..] {
        [Decision::Edition { rivals, .. }] => rivals.len(),
        other => panic!("{other:?}"),
    };
    assert_eq!((found.release, rivals), (id(1), 1));
}

/// A length that another service delivered too: the catalog is wrong. Not
/// for a file that may be cut off, and only for that recording.
#[test]
fn a_length_that_came_twice_is_believed() {
    let mut files = named(SIX);
    let (track_ms, short) = (length("Third Man"), length("Third Man") - 40_000);
    files[2].facts.sound.length_ms = short;
    let six = || vec![edition(1, &[SIX])];
    assert_eq!(unclear(&files, six()), Unclear::OtherLength);
    let heard = |recording, length_ms| Wishes {
        heard: vec![HeardLength {
            recording: id(recording),
            length_ms,
        }],
        ..Wishes::default()
    };
    let choice = wished(&files, six(), &heard(1003, short + 2_000));
    let Choice::Fits(found) = choice else {
        panic!("{choice:?}");
    };
    assert_eq!(found.tracks, straight(6));
    let [Decision::LengthsBelieved { lengths }] = &found.decisions[..] else {
        panic!("{:?}", found.decisions);
    };
    assert_eq!(
        (lengths[0].length_ms, lengths[0].track_ms),
        (short, track_ms)
    );
    for wishes in [heard(1003, short + 9_000), heard(1004, short)] {
        let choice = wished(&files, six(), &wishes);
        assert!(matches!(choice, Choice::Unclear { .. }), "{choice:?}");
    }
    // Nobody can tell whether the end of this one is missing.
    files[2].facts.whole = false;
    let choice = wished(&files, six(), &heard(1003, short));
    assert!(matches!(choice, Choice::Unclear { .. }), "{choice:?}");
    // One that is too long misses nothing.
    files[2].facts.sound.length_ms = track_ms + 40_000;
    let choice = wished(&files, six(), &heard(1003, track_ms + 40_000));
    assert!(matches!(choice, Choice::Fits(_)), "{choice:?}");
}

/// Two shops have the same previews.
#[test]
fn an_album_of_other_lengths_is_never_believed() {
    let mut files = named(SIX);
    let wishes = |count: usize| Wishes {
        heard: (1001..)
            .take(count)
            .map(|recording| HeardLength {
                recording: id(recording),
                length_ms: 30_000,
            })
            .collect(),
        ..Wishes::default()
    };
    for (count, believed) in [(2, true), (3, false), (6, false)] {
        for file in &mut files[..count] {
            file.facts.sound.length_ms = 30_000;
        }
        let choice = wished(&files, vec![edition(1, &[SIX])], &wishes(count));
        match choice {
            Choice::Fits(_) => assert!(believed, "{count}"),
            Choice::Unclear {
                reason, lengths, ..
            } => {
                assert!(!believed, "{count}");
                assert_eq!((reason, lengths.len()), (Unclear::OtherLength, count));
            }
            Choice::WrongAlbum { .. } => panic!("{count}"),
        }
    }
}

/// The list for the admin: what each edition would make of the files, those
/// with other tracks first.
#[test]
fn candidates_say_what_comes_of_them() {
    let other = ["One", "Second", "Third Man", "Fourth", "Five Alive", "Else"];
    let mut second = edition(50, &[&other]);
    second.discs[0][5].recording = id(77);
    let foreign = edition(60, &[&["Nothing", "Of This"]]);
    let same = (1..=20).map(|number| edition(number, &[SIX]));
    let editions: Vec<Edition> = same.chain([second, foreign]).collect();
    let mut files = named(&SIX[..5]);
    files[0].facts.sound.length_ms += 60_000;
    let choice = choose(&files, &album(editions.clone()), None, None);
    let Choice::Unclear {
        reason, candidates, ..
    } = choice
    else {
        panic!("{choice:?}");
    };
    assert_eq!(reason, Unclear::OtherLength);
    assert_eq!(candidates.len(), MAX_CANDIDATES);
    assert_eq!(candidates[1].release, id(50));
    assert_eq!(candidates[1].missing[0].title, "Else");
    for candidate in candidates {
        assert_eq!((candidate.fit, candidate.tracks), (5, 6));
        assert_eq!(candidate.reason, reason);
        // Chosen, it is just that.
        let chosen = Some(candidate.release);
        let choice = choose(&files, &album(editions.clone()), None, chosen);
        assert!(
            matches!(&choice, Choice::Fits(fit) if Some(fit.release) == chosen
                && fit.missing.len() == candidate.missing.len()),
            "{choice:?}"
        );
    }
    // No edition of this album: as if nothing had been chosen.
    let choice = choose(&files, &album(editions), None, Some(id(4711)));
    assert!(matches!(choice, Choice::Unclear { .. }), "{choice:?}");
}
