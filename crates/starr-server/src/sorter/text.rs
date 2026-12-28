//! Texts with names in them that fit into a report
//! ([`REPORT_TEXT_MAX_CHARS`]).

use starr_core::service_report::REPORT_TEXT_MAX_CHARS;

/// Longest text Starr takes, in characters.
pub const MAX_TEXT: usize = REPORT_TEXT_MAX_CHARS;

/// Stands before a question that was answered for other files.
pub const CHANGED: &str = "The files changed since you decided. ";

/// Longest question: [`CHANGED`] has room before it.
pub const MAX_QUESTION: usize = MAX_TEXT - CHANGED.len();

pub fn length(text: &str) -> usize {
    text.chars().count()
}

/// The beginning of `text` where all of it has no room.
pub fn start(text: &str, room: usize) -> String {
    if length(text) <= room {
        return text.to_owned();
    }
    let kept = text.chars().take(room.saturating_sub(1));
    kept.chain(['…']).collect()
}

/// The end of a path: there it says most.
pub fn end(path: &str, room: usize) -> String {
    let all = length(path);
    if all <= room {
        return path.to_owned();
    }
    let kept = path.chars().skip(all - room.saturating_sub(1));
    ['…'].into_iter().chain(kept).collect()
}

/// As many of the names as there is room for, whole, and how many more there
/// are. Only the first is shortened if not even that one fits.
pub fn list(names: &[String], room: usize) -> String {
    let Some(first) = names.first() else {
        return String::new();
    };
    let more = |named: usize| match names.len() - named {
        0 => String::new(),
        left => format!(" and {left} more"),
    };
    let mut best = None;
    let mut text = String::new();
    for (at, name) in names.iter().enumerate() {
        if at > 0 {
            text.push_str(", ");
        }
        text.push_str(name);
        if length(&text) > room {
            break;
        }
        let whole = format!("{text}{}", more(at + 1));
        if length(&whole) <= room {
            best = Some(whole);
        }
    }
    best.unwrap_or_else(|| {
        let more = more(1);
        start(first, room.saturating_sub(length(&more))) + &more
    })
}

/// Sentences, each with a list at its end or an empty one. The lists share
/// the room: what a short one leaves, the longer ones get.
pub fn sentences(parts: &[(String, Vec<String>)]) -> String {
    const BETWEEN: &str = ". ";
    let fixed: usize = parts.iter().map(|(text, _)| length(text)).sum();
    let between = length(BETWEEN) * parts.len().saturating_sub(1);
    let mut room = MAX_TEXT.saturating_sub(fixed + between);
    let mut lists: Vec<(usize, String)> = parts
        .iter()
        .enumerate()
        .map(|(at, _)| (at, String::new()))
        .collect();
    let whole = |at: usize| -> usize { parts[at].1.iter().map(|name| length(name) + 2).sum() };
    lists.sort_by_key(|&(at, _)| whole(at));
    let mut waiting = lists.len();
    for (at, text) in &mut lists {
        *text = list(&parts[*at].1, room / waiting);
        room -= length(text);
        waiting -= 1;
    }
    lists.sort_by_key(|&(at, _)| at);
    let whole: Vec<String> = parts
        .iter()
        .zip(lists)
        .map(|((text, _), (_, list))| format!("{text}{list}"))
        .collect();
    whole.join(BETWEEN)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(names: &[&str]) -> Vec<String> {
        names.iter().map(|&name| name.to_owned()).collect()
    }

    #[test]
    fn a_list_has_whole_names_and_says_how_many_more_there_are() {
        let all = names(&["One", "Two", "Three"]);
        assert_eq!(list(&all, 15), "One, Two, Three");
        assert_eq!(list(&all, 14), "One and 2 more");
        assert_eq!(list(&all, 13), "O… and 2 more");
        assert_eq!(list(&all[..1], 2), "O…");
        assert_eq!(list(&[], 10), "");
        let many = vec!["ü".to_owned(); 1_000];
        for room in 14..200 {
            let text = list(&many, room);
            assert!(length(&text) <= room, "{room}: {text}");
            assert!(text.ends_with(" more"), "{text}");
        }
    }

    #[test]
    fn a_path_is_known_by_its_end() {
        assert_eq!(end("Band/Album (1997)", 17), "Band/Album (1997)");
        assert_eq!(end("Band/Album (1997)", 13), "…Album (1997)");
        assert_eq!(start("Band/Album", 5), "Band…");
    }

    #[test]
    fn lists_share_the_room_and_every_sentence_is_there() {
        let long = vec!["01 - A File of a Usual Name.flac".to_owned(); 100];
        let part = |text: &str, names: &[String]| (text.to_owned(), names.to_vec());
        let text = sentences(&[
            part("Kept: ", &long),
            part("Nothing else", &[]),
            part("Missing: ", &long),
            part("Left: ", &long[..1]),
        ]);
        assert!(length(&text) <= MAX_TEXT, "{text}");
        assert!(text.starts_with("Kept: 01 - A File"), "{text}");
        assert!(text.contains(" more. Nothing else. Missing: 01"), "{text}");
        let whole = " more. Left: 01 - A File of a Usual Name.flac";
        assert!(text.ends_with(whole), "{text}");
    }
}
