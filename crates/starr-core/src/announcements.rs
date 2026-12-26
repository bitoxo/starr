//! What admins announce to members: how long it may be, what is left of
//! text somebody typed, and who can be meant. Pure logic.

use chrono::TimeDelta;
use serde::{Deserialize, Serialize};

use crate::album_notes::line;
use crate::categories::is_private;
use crate::members::Category;

/// Characters a title may have.
pub const MAX_TITLE: usize = 80;
/// Characters a text may have.
pub const MAX_TEXT: usize = 1000;
/// Characters a link may have.
pub const MAX_LINK: usize = 2000;
/// How long announcements are kept, like the notifications about them; none
/// can end later.
pub const KEPT_FOR: TimeDelta = TimeDelta::days(180);

/// The title as one line of printable characters; none if nothing is left
/// or it is too long.
#[must_use]
pub fn title(typed: &str) -> Option<String> {
    let title = line(typed);
    (1..=MAX_TITLE)
        .contains(&title.chars().count())
        .then_some(title)
}

/// The text with its line breaks and otherwise printable characters; none
/// if nothing is left or it is too long.
#[must_use]
pub fn text(typed: &str) -> Option<String> {
    let lines: Vec<String> = typed
        .replace("\r\n", "\n")
        .split(['\n', '\r'])
        .map(line)
        .collect();
    let text = lines.join("\n").trim().to_owned();
    (1..=MAX_TEXT)
        .contains(&text.chars().count())
        .then_some(text)
}

/// Who gets an announcement: active members, all of them or some.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Audience {
    Everybody,
    /// Those who may use one of these categories, as long as it is on.
    Categories {
        categories: Vec<Category>,
    },
    Members {
        members: Vec<i64>,
    },
}

impl Audience {
    /// Everything named once and in order. None if nobody is named, or a
    /// private category: the announcement itself would tell who uses it.
    #[must_use]
    pub fn check(self) -> Option<Self> {
        match self {
            Self::Everybody => Some(Self::Everybody),
            Self::Categories { mut categories } => {
                categories.sort_unstable();
                categories.dedup();
                (!categories.is_empty() && !categories.iter().any(|c| is_private(*c)))
                    .then_some(Self::Categories { categories })
            }
            Self::Members { mut members } => {
                members.sort_unstable();
                members.dedup();
                (!members.is_empty()).then_some(Self::Members { members })
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_title_is_one_printable_line() {
        assert_eq!(
            title("  Down\r\nBcc: x@example.org\u{0}\u{202e} on\tSunday ").as_deref(),
            Some("Down Bcc: x@example.org on Sunday")
        );
        assert_eq!(title("<b>&</b>").as_deref(), Some("<b>&</b>"));
        assert_eq!(title(" \n\u{7} "), None);
        assert_eq!(title(&"ü".repeat(80)).map(|t| t.chars().count()), Some(80));
        assert_eq!(title(&"ü".repeat(81)), None);
    }

    #[test]
    fn a_text_keeps_its_line_breaks_and_nothing_else_unprintable() {
        assert_eq!(
            text("\n One\r\n\r\nTwo\rthree\u{1b}[31m\u{2066}\n\n").as_deref(),
            Some("One\n\nTwo\nthree [31m")
        );
        assert_eq!(text("\r\n \n"), None);
        assert!(text(&"x".repeat(1000)).is_some());
        assert_eq!(text(&"x".repeat(1001)), None);
    }

    #[test]
    fn a_private_category_or_nobody_is_no_audience() {
        use Category::{Adult, Movies, Music};
        let of = |categories: &[Category]| {
            Audience::Categories {
                categories: categories.to_vec(),
            }
            .check()
        };
        assert_eq!(of(&[]), None);
        assert_eq!(of(&[Adult]), None);
        assert_eq!(of(&[Music, Adult]), None);
        assert_eq!(
            of(&[Music, Movies, Music]),
            Some(Audience::Categories {
                categories: vec![Movies, Music]
            })
        );
        assert_eq!(Audience::Members { members: vec![] }.check(), None);
        assert_eq!(
            Audience::Members {
                members: vec![3, 1, 3]
            }
            .check(),
            Some(Audience::Members {
                members: vec![1, 3]
            })
        );
        assert_eq!(Audience::Everybody.check(), Some(Audience::Everybody));
    }
}
