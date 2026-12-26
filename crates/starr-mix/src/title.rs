//! What a mix and its tracks say about themselves: as data, so that every
//! place can word it in its own way, and a title from fixed building blocks.

use chrono::{Datelike, Weekday};
use serde::{Deserialize, Serialize};
use starr_core::language::Language;
use starr_core::listening::TimeZone;

use crate::history::{PartOfDay, local};
use crate::occasions::Occasion;

/// A month or a year on the member's calendar.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Period {
    Year(i32),
    /// January is 1.
    Month {
        year: i32,
        month: u32,
    },
}

/// The artists a mix is named after, as the household's tracks write them.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Names(pub Vec<String>);

/// Names no artist: what a member listens to stays out of logs.
impl std::fmt::Debug for Names {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Names({})", self.0.len())
    }
}

/// The artist a mix is around, as the household's tracks write them.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Name(pub String);

/// Names no artist, like [`Names`].
impl std::fmt::Debug for Name {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Name")
    }
}

/// Why a mix exists.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum About {
    /// What was played again and again since a time (Unix seconds), out of so
    /// many plays.
    OnRepeat { since: i64, plays: u32 },
    /// What was played in a period, out of so many plays.
    BackThen { period: Period, plays: u32 },
    /// What is played at this time of day, out of so many plays. The weekday
    /// is that of the mix: the plays are those of every day.
    YourDay {
        weekday: Weekday,
        part: PartOfDay,
        plays: u32,
    },
    /// A corner of the member's taste: artists they play together, named
    /// after those they play most, with so many plays of them. The slot is
    /// that of [`crate::Family::YourMix`], from 1.
    YourMix {
        slot: u8,
        artists: Names,
        plays: u32,
    },
    /// Songs in the library the member never played, of so many there are,
    /// for one with so many plays.
    NeverHeard { songs: u32, plays: u32 },
    /// An artist the member plays a lot, with so many plays, and so many
    /// artists they play beside them.
    AroundArtist {
        artist: Name,
        plays: u32,
        beside: u32,
    },
    /// What goes with an occasion by its sound, out of so many songs in the
    /// library that do.
    Occasion { occasion: Occasion, songs: u32 },
}

/// Why a track is in a mix.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Reason {
    /// Played so often since its first play in the time the mix looks at
    /// (Unix seconds).
    PlayedSince { since: i64, plays: u32 },
    /// Played so often in that period.
    PlayedIn { period: Period, plays: u32 },
    /// Played so often in that part of the day.
    PlayedAt { part: PartOfDay, plays: u32 },
    /// Not (or only once) played in that part of the day itself, but its
    /// leading artist was, so often.
    ArtistPlayedAt { part: PartOfDay, plays: u32 },
    /// Played so often, the last time then (Unix seconds).
    PlayedLast { plays: u32, last: i64 },
    /// Never played, but its leading artist was, so often.
    ArtistPlayed { plays: u32 },
    /// Never played, by an artist hardly played yet (at most once), with a
    /// guest who was, so often.
    GuestPlayed { plays: u32 },
    /// Never played, by an artist hardly played yet (at most once), in a
    /// genre that was, so often.
    GenrePlayed { plays: u32 },
    /// Played so often (or never), by an artist the member played beside the
    /// one the mix is around in so many listening sessions.
    Beside { sessions: u32, plays: u32 },
}

impl About {
    /// The mix's title.
    #[must_use]
    pub fn title(&self, language: Language) -> String {
        match (self, language) {
            (Self::OnRepeat { .. }, Language::English) => "On repeat".into(),
            (Self::OnRepeat { .. }, Language::German) => "In Dauerschleife".into(),
            (Self::BackThen { period, .. }, Language::English) => match *period {
                Period::Year(year) => format!("Your {year}"),
                Period::Month { year, month } => {
                    format!("Your {} {year}", name_of(&MONTHS_EN, month))
                }
            },
            (Self::BackThen { period, .. }, Language::German) => match *period {
                Period::Year(year) => format!("Dein {year}"),
                Period::Month { year, month } => {
                    format!("Dein {} {year}", name_of(&MONTHS_DE, month))
                }
            },
            (Self::YourDay { weekday, part, .. }, Language::English) => {
                let part = match part {
                    PartOfDay::Morning => "morning",
                    PartOfDay::Afternoon => "afternoon",
                    PartOfDay::Evening => "evening",
                    PartOfDay::Night => "night",
                };
                format!("Your {} {part}", weekday_en(*weekday))
            }
            (Self::YourDay { weekday, part, .. }, Language::German) => {
                let (your, part) = match part {
                    PartOfDay::Morning => ("Dein", "morgen"),
                    PartOfDay::Afternoon => ("Dein", "nachmittag"),
                    PartOfDay::Evening => ("Dein", "abend"),
                    PartOfDay::Night => ("Deine", "nacht"),
                };
                format!("{your} {}{part}", weekday_de(*weekday))
            }
            (Self::YourMix { artists, .. }, _) => corner_title(&artists.0, language),
            (Self::NeverHeard { .. }, Language::English) => "Already here, never heard".into(),
            (Self::NeverHeard { .. }, Language::German) => "Schon da, nie gehört".into(),
            (Self::AroundArtist { artist, .. }, Language::English) => {
                format!("Around {}", artist.0)
            }
            (Self::AroundArtist { artist, .. }, Language::German) => {
                format!("Rund um {}", artist.0)
            }
            (Self::Occasion { occasion, .. }, language) => match (occasion, language) {
                (Occasion::WindDown, Language::English) => "Wind down",
                (Occasion::WindDown, Language::German) => "Runterkommen",
                (Occasion::Party, _) => "Party",
                (Occasion::Sport, _) => "Sport",
            }
            .into(),
        }
    }

    /// Why the mix exists and whose it is, in two sentences for its
    /// description. No figures: the admins of a music server can read it.
    #[must_use]
    pub const fn description(&self, language: Language) -> &'static str {
        match (self, language) {
            (Self::OnRepeat { .. }, Language::English) => {
                "What you keep playing at the moment, renewed by Starr every Monday. \
                 Change it, and it's yours: Starr then leaves it alone."
            }
            (Self::OnRepeat { .. }, Language::German) => {
                "Was du gerade immer wieder hörst, jeden Montag neu von Starr. \
                 Änderst du etwas, gehört die Playlist dir: Starr lässt sie dann in Ruhe."
            }
            (Self::BackThen { .. }, Language::English) => {
                "What you listened to back then. Starr picks another time every Monday. \
                 Change it, and it's yours: Starr then leaves it alone."
            }
            (Self::BackThen { .. }, Language::German) => {
                "Was du damals gehört hast. Jeden Montag sucht Starr eine andere Zeit aus. \
                 Änderst du etwas, gehört die Playlist dir: Starr lässt sie dann in Ruhe."
            }
            (Self::YourDay { .. }, Language::English) => {
                "What you like to hear at this time of day, renewed by Starr four times a day. \
                 Change it, and it's yours: Starr then leaves it alone."
            }
            (Self::YourDay { .. }, Language::German) => {
                "Was du um diese Tageszeit gern hörst, viermal am Tag neu von Starr. \
                 Änderst du etwas, gehört die Playlist dir: Starr lässt sie dann in Ruhe."
            }
            (Self::YourMix { .. }, Language::English) => {
                "One corner of your taste: songs you love, some you haven't heard in a while \
                 and a few you don't know yet, renewed by Starr every day. \
                 Change it, and it's yours: Starr then leaves it alone."
            }
            (Self::YourMix { .. }, Language::German) => {
                "Eine Ecke deines Geschmacks: Songs, die du liebst, einige, die du länger nicht \
                 gehört hast, und ein paar, die du noch nicht kennst, jeden Tag neu von Starr. \
                 Änderst du etwas, gehört die Playlist dir: Starr lässt sie dann in Ruhe."
            }
            (Self::NeverHeard { .. }, Language::English) => {
                "Songs already in your library that you have never played, by artists you like \
                 and others close to them, renewed by Starr every Monday. \
                 Change it, and it's yours: Starr then leaves it alone."
            }
            (Self::NeverHeard { .. }, Language::German) => {
                "Songs aus deiner Bibliothek, die du noch nie gehört hast, von Künstlern, die du \
                 magst, und anderen, die ihnen nahe sind, jeden Montag neu von Starr. \
                 Änderst du etwas, gehört die Playlist dir: Starr lässt sie dann in Ruhe."
            }
            (Self::AroundArtist { .. }, Language::English) => {
                "An artist you play a lot and the artists you play beside them, \
                 another artist every Monday, picked by Starr. \
                 Change it, and it's yours: Starr then leaves it alone."
            }
            (Self::AroundArtist { .. }, Language::German) => {
                "Ein Künstler, den du oft hörst, und die Künstler, die du mit ihm hörst, \
                 jeden Montag ein anderer, ausgesucht von Starr. \
                 Änderst du etwas, gehört die Playlist dir: Starr lässt sie dann in Ruhe."
            }
            (Self::Occasion { occasion, .. }, Language::English) => match occasion {
                Occasion::WindDown => {
                    "Songs that sound calm, first the ones you play, picked by Starr by their sound \
                     and renewed every Monday. \
                     Change it, and it's yours: Starr then leaves it alone."
                }
                Occasion::Party => {
                    "Songs that sound like a party, first the ones you play, picked by Starr by \
                     their sound and renewed every Monday. \
                     Change it, and it's yours: Starr then leaves it alone."
                }
                Occasion::Sport => {
                    "Songs with a pace for sport, first the ones you play, picked by Starr by their \
                     sound and renewed every Monday. \
                     Change it, and it's yours: Starr then leaves it alone."
                }
            },
            (Self::Occasion { occasion, .. }, Language::German) => match occasion {
                Occasion::WindDown => {
                    "Songs, die ruhig klingen, zuerst die, die du hörst, von Starr nach ihrem \
                     Klang ausgesucht, jeden Montag neu. \
                     Änderst du etwas, gehört die Playlist dir: Starr lässt sie dann in Ruhe."
                }
                Occasion::Party => {
                    "Songs, die nach Party klingen, zuerst die, die du hörst, von Starr nach \
                     ihrem Klang ausgesucht, jeden Montag neu. \
                     Änderst du etwas, gehört die Playlist dir: Starr lässt sie dann in Ruhe."
                }
                Occasion::Sport => {
                    "Songs mit dem Tempo für Sport, zuerst die, die du hörst, von Starr nach \
                     ihrem Klang ausgesucht, jeden Montag neu. \
                     Änderst du etwas, gehört die Playlist dir: Starr lässt sie dann in Ruhe."
                }
            },
        }
    }

    /// The name of an edition the member keeps: the mix's title and the day
    /// it was put together (Unix seconds) by the clock of `zone`.
    #[must_use]
    pub fn kept_title(&self, language: Language, zone: &TimeZone, built_at: i64) -> String {
        let title = self.title(language);
        let day = local(zone, built_at);
        let (year, month, day) = (day.year(), day.month(), day.day());
        match language {
            Language::English => {
                format!("{title} ({} {day}, {year})", name_of(&MONTHS_EN, month))
            }
            Language::German => format!("{title} ({day}. {} {year})", name_of(&MONTHS_DE, month)),
        }
    }

    /// What it says about itself in the music app: unlike the mix's own
    /// playlist, it stays as it is.
    #[must_use]
    pub const fn kept_description(language: Language) -> &'static str {
        match language {
            Language::English => {
                "An edition of a Starr mix you kept. It's yours: Starr doesn't change or remove it."
            }
            Language::German => {
                "Eine Ausgabe eines Mixes von Starr, die du behalten hast. \
                 Sie gehört dir: Starr ändert und löscht sie nicht."
            }
        }
    }
}

/// "A, B and more": the corner's leading artists, and that there are others.
fn corner_title(artists: &[String], language: Language) -> String {
    let more = match language {
        Language::English => "and more",
        Language::German => "und mehr",
    };
    match artists {
        [] => match language {
            Language::English => "Your mix".to_owned(),
            Language::German => "Dein Mix".to_owned(),
        },
        [one] => format!("{one} {more}"),
        [first, second, ..] => format!("{first}, {second} {more}"),
    }
}

const MONTHS_EN: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];

const MONTHS_DE: [&str; 12] = [
    "Januar",
    "Februar",
    "März",
    "April",
    "Mai",
    "Juni",
    "Juli",
    "August",
    "September",
    "Oktober",
    "November",
    "Dezember",
];

/// The calendar only gives months from 1 to 12.
fn name_of(names: &[&'static str; 12], month: u32) -> &'static str {
    (1..)
        .zip(names)
        .find(|(n, _)| *n == month)
        .map_or("", |(_, name)| name)
}

fn weekday_en(day: Weekday) -> &'static str {
    match day {
        Weekday::Mon => "Monday",
        Weekday::Tue => "Tuesday",
        Weekday::Wed => "Wednesday",
        Weekday::Thu => "Thursday",
        Weekday::Fri => "Friday",
        Weekday::Sat => "Saturday",
        Weekday::Sun => "Sunday",
    }
}

fn weekday_de(day: Weekday) -> &'static str {
    match day {
        Weekday::Mon => "Montag",
        Weekday::Tue => "Dienstag",
        Weekday::Wed => "Mittwoch",
        Weekday::Thu => "Donnerstag",
        Weekday::Fri => "Freitag",
        Weekday::Sat => "Samstag",
        Weekday::Sun => "Sonntag",
    }
}
