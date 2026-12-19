//! What a member's plays tell about their listening: the calendar they are
//! counted in ([`TimeZone`]) and the songs, albums and artists they add up
//! to ([`Tally`]).

use std::collections::HashMap;

use chrono::{DateTime, Datelike, NaiveDate, Offset, TimeZone as _, Utc};

/// A time zone by its IANA name, with its daylight saving and all changes of
/// the past.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TimeZone(chrono_tz::Tz);

/// A stretch of time within one calendar year in which a time zone's clocks
/// were not changed: in it, local time is UTC plus `offset_seconds`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LocalSpan {
    /// The year on the local calendar.
    pub year: i32,
    pub offset_seconds: i32,
    /// Unix seconds.
    pub from: i64,
    /// Unix seconds, not included.
    pub until: i64,
}

/// How far apart clocks are looked at. Since 2000, the year of the earliest
/// play, they were never changed twice in less than six days (parts of Brazil
/// gave up daylight saving after a week in October 2000).
const LOOK_SECONDS: i64 = 3 * 86_400;

impl TimeZone {
    /// `None` for a name that is not in the IANA database Starr was built
    /// with.
    #[must_use]
    pub fn parse(name: &str) -> Option<Self> {
        name.parse().ok().map(Self)
    }

    fn offset_at(self, unix_seconds: i64) -> i32 {
        DateTime::from_timestamp(unix_seconds, 0).map_or(0, |at: DateTime<Utc>| {
            self.0
                .offset_from_utc_datetime(&at.naive_utc())
                .fix()
                .local_minus_utc()
        })
    }

    /// The time from `from` up to and including `to` (Unix seconds), in order
    /// and without gaps: two or three spans a year.
    #[must_use]
    pub fn spans(self, from: i64, to: i64) -> Vec<LocalSpan> {
        let end = to.saturating_add(1);
        let mut spans = Vec::new();
        let mut start = from;
        while start < end {
            let offset_seconds = self.offset_at(start);
            let until = self.next_change(start, offset_seconds, end);
            while start < until {
                let Some(year) = DateTime::from_timestamp(start + i64::from(offset_seconds), 0)
                    .map(|local| local.year())
                else {
                    return spans;
                };
                let next_year = NaiveDate::from_ymd_opt(year + 1, 1, 1).map_or(i64::MAX, |day| {
                    day.and_time(chrono::NaiveTime::MIN).and_utc().timestamp()
                        - i64::from(offset_seconds)
                });
                let until = until.min(next_year);
                spans.push(LocalSpan {
                    year,
                    offset_seconds,
                    from: start,
                    until,
                });
                start = until;
            }
        }
        spans
    }

    /// The first second after `start` with another offset than `offset`, at
    /// most `end`.
    fn next_change(self, start: i64, offset: i32, end: i64) -> i64 {
        let mut same = start;
        while same < end {
            let mut other = (same + LOOK_SECONDS).min(end);
            if self.offset_at(other) == offset {
                same = other;
                continue;
            }
            while other - same > 1 {
                let middle = same + (other - same) / 2;
                if self.offset_at(middle) == offset {
                    same = middle;
                } else {
                    other = middle;
                }
            }
            return other;
        }
        end
    }
}

/// How often and how long something was heard.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Heard {
    pub plays: u64,
    /// Time heard where the source says it, else the track's length; zero for
    /// plays with neither.
    pub milliseconds: u64,
}

impl Heard {
    pub fn add(&mut self, other: Self) {
        self.plays += other.plays;
        self.milliseconds += other.milliseconds;
    }
}

/// A song, album or artist with what was heard of it.
#[derive(Clone, PartialEq, Eq)]
pub struct Favourite {
    pub name: String,
    /// Whose song or album it is; empty for an artist.
    pub artist: String,
    pub heard: Heard,
}

/// Names no song: what a member listens to stays out of logs.
impl std::fmt::Debug for Favourite {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Favourite({:?})", self.heard)
    }
}

/// One description of a song and what was heard of it.
#[derive(Clone, Copy)]
pub struct DescribedSong<'a> {
    /// The artist, without guests where the source lists artists singly.
    pub artist: &'a str,
    pub title: &'a str,
    pub album: Option<&'a str>,
    pub heard: Heard,
}

/// Names no song, like [`Favourite`].
impl std::fmt::Debug for DescribedSong<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "DescribedSong({:?})", self.heard)
    }
}

/// Adds up plays by song, album and artist.
///
/// The same song comes in several descriptions: with and without IDs, from
/// another album, in another spelling. Here it is one song when the artist
/// and the title read the same ([`reading`]); an album likewise. IDs are not
/// looked at, as only some sources have them. So a live take with the title
/// of the studio one counts with it, and "Title - Remastered" does not count
/// with "Title". Only this count is grouped; the stored songs stay apart.
#[derive(Default)]
pub struct Tally {
    songs: Groups,
    albums: Groups,
    artists: Groups,
}

impl std::fmt::Debug for Tally {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Tally(..)")
    }
}

impl Tally {
    pub fn add(&mut self, song: DescribedSong<'_>) {
        let artist = reading(song.artist);
        self.songs.add(&artist, song.title, song.artist, song.heard);
        if let Some(album) = song.album {
            self.albums.add(&artist, album, song.artist, song.heard);
        }
        self.artists.add("", song.artist, "", song.heard);
    }

    #[must_use]
    pub fn song_count(&self) -> usize {
        self.songs.0.len()
    }

    #[must_use]
    pub fn artist_count(&self) -> usize {
        self.artists.0.len()
    }

    /// The `limit` songs played most often, the first one most.
    #[must_use]
    pub fn top_songs(&self, limit: usize) -> Vec<Favourite> {
        self.songs.top(limit)
    }

    #[must_use]
    pub fn top_albums(&self, limit: usize) -> Vec<Favourite> {
        self.albums.top(limit)
    }

    #[must_use]
    pub fn top_artists(&self, limit: usize) -> Vec<Favourite> {
        self.artists.top(limit)
    }
}

struct Group {
    name: String,
    artist: String,
    /// Plays of the description whose spelling is shown.
    spelling_plays: u64,
    heard: Heard,
}

#[derive(Default)]
struct Groups(HashMap<String, Group>);

impl Groups {
    /// `within`: the [`reading`] that tells equal names apart.
    fn add(&mut self, within: &str, name: &str, artist: &str, heard: Heard) {
        let mut key = reading(name);
        key.push('\n');
        key.push_str(within);
        let group = self.0.entry(key).or_insert_with(|| Group {
            name: name.to_owned(),
            artist: artist.to_owned(),
            spelling_plays: heard.plays,
            heard: Heard::default(),
        });
        group.heard.add(heard);
        // The most played spelling is shown; which one wins a tie must not
        // depend on the order.
        let ahead = heard.plays.cmp(&group.spelling_plays);
        if ahead.is_gt()
            || (ahead.is_eq() && (name, artist) < (group.name.as_str(), group.artist.as_str()))
        {
            name.clone_into(&mut group.name);
            artist.clone_into(&mut group.artist);
            group.spelling_plays = heard.plays;
        }
    }

    fn top(&self, limit: usize) -> Vec<Favourite> {
        let mut groups: Vec<&Group> = self.0.values().collect();
        let order = |a: &&Group, b: &&Group| {
            (b.heard.plays, b.heard.milliseconds)
                .cmp(&(a.heard.plays, a.heard.milliseconds))
                .then_with(|| (&a.name, &a.artist).cmp(&(&b.name, &b.artist)))
        };
        if limit < groups.len() {
            groups.select_nth_unstable_by(limit, order);
            groups.truncate(limit);
        }
        groups.sort_unstable_by(order);
        groups
            .into_iter()
            .map(|group| Favourite {
                name: group.name.clone(),
                artist: group.artist.clone(),
                heard: group.heard,
            })
            .collect()
    }
}

/// How a name reads: the same for upper and lower case, for any amount of
/// white space, and for straight and typographic apostrophes, quotes and
/// hyphens.
fn reading(name: &str) -> String {
    let mut read = String::with_capacity(name.len());
    for word in name.split_whitespace() {
        if !read.is_empty() {
            read.push(' ');
        }
        for c in word.chars() {
            match c {
                '‘' | '’' | 'ʼ' | '´' | '`' => read.push('\''),
                '“' | '”' | '„' => read.push('"'),
                '‐' | '‑' | '–' | '—' => read.push('-'),
                _ => read.extend(c.to_lowercase()),
            }
        }
    }
    read
}

#[cfg(test)]
mod tests {
    use super::*;

    fn unix(rfc3339: &str) -> i64 {
        DateTime::parse_from_rfc3339(rfc3339).unwrap().timestamp()
    }

    fn spans(zone: &str, from: &str, to: &str) -> Vec<(i32, i32, i64, i64)> {
        TimeZone::parse(zone)
            .unwrap()
            .spans(unix(from), unix(to))
            .into_iter()
            .map(|s| (s.year, s.offset_seconds, s.from, s.until))
            .collect()
    }

    #[test]
    fn a_year_is_cut_where_the_clocks_change_and_at_the_local_new_year() {
        let spring = unix("2020-03-29T01:00:00Z");
        let autumn = unix("2020-10-25T01:00:00Z");
        let new_year = unix("2020-12-31T23:00:00Z");
        let (from, to) = ("2020-01-10T00:00:00Z", "2021-01-10T00:00:00Z");
        assert_eq!(
            spans("Europe/Vienna", from, to),
            [
                (2020, 3600, unix(from), spring),
                (2020, 7200, spring, autumn),
                (2020, 3600, autumn, new_year),
                (2021, 3600, new_year, unix(to) + 1),
            ]
        );
    }

    #[test]
    fn a_zone_has_the_rules_of_the_time_asked_about() {
        // Moscow gave up daylight saving in 2011 and changed again in 2014.
        let offsets = |from, to| -> Vec<i32> {
            spans("Europe/Moscow", from, to)
                .iter()
                .map(|s| s.1 / 3600)
                .collect()
        };
        assert_eq!(
            offsets("2009-01-02T00:00:00Z", "2009-12-01T00:00:00Z"),
            [3, 4, 3]
        );
        assert_eq!(
            offsets("2014-01-02T00:00:00Z", "2014-12-01T00:00:00Z"),
            [4, 3]
        );
        assert_eq!(offsets("2020-01-02T00:00:00Z", "2020-12-01T00:00:00Z"), [3]);
        // Offsets of less than an hour.
        let kathmandu = spans(
            "Asia/Kathmandu",
            "2020-05-01T00:00:00Z",
            "2020-05-02T00:00:00Z",
        );
        assert_eq!(kathmandu[0].1, 20_700);
    }

    #[test]
    fn spans_cover_every_second_once_in_every_zone() {
        let (from, to) = (unix("2000-01-01T00:00:00Z"), unix("2027-01-01T00:00:00Z"));
        for zone in chrono_tz::TZ_VARIANTS {
            let spans = TimeZone(zone).spans(from, to);
            assert_eq!(spans.first().unwrap().from, from, "{zone}");
            assert_eq!(spans.last().unwrap().until, to + 1, "{zone}");
            for pair in spans.windows(2) {
                assert_eq!(pair[0].until, pair[1].from, "{zone}");
            }
            for span in &spans {
                let inside = (span.from..span.until).step_by(37 * 3600);
                for at in inside.chain([span.until - 1]) {
                    let local = DateTime::from_timestamp(at, 0)
                        .unwrap()
                        .with_timezone(&zone);
                    assert_eq!(local.year(), span.year, "{zone} {at}");
                    assert_eq!(
                        local.offset().fix().local_minus_utc(),
                        span.offset_seconds,
                        "{zone} {at}"
                    );
                }
            }
        }
    }

    #[test]
    fn no_time_has_no_spans_and_one_second_has_one() {
        let utc = TimeZone::parse("UTC").unwrap();
        assert_eq!(utc.spans(10, 9), []);
        assert_eq!(utc.spans(10, 10).len(), 1);
    }

    #[test]
    fn unknown_zones_are_refused() {
        for name in [
            "",
            "Europe/Nowhere",
            "Etc/Unknown",
            "+02:00",
            "europe/vienna\0",
        ] {
            assert_eq!(TimeZone::parse(name), None, "{name}");
        }
        // An old name browsers still send.
        assert!(TimeZone::parse("Asia/Calcutta").is_some());
    }

    fn song<'a>(
        artist: &'a str,
        title: &'a str,
        album: Option<&'a str>,
        plays: u64,
    ) -> DescribedSong<'a> {
        DescribedSong {
            artist,
            title,
            album,
            heard: Heard {
                plays,
                milliseconds: plays * 1000,
            },
        }
    }

    fn tally(songs: &[DescribedSong<'_>]) -> Tally {
        let mut tally = Tally::default();
        for song in songs {
            tally.add(*song);
        }
        tally
    }

    fn named(favourites: &[Favourite]) -> Vec<(&str, &str, u64)> {
        favourites
            .iter()
            .map(|f| (f.name.as_str(), f.artist.as_str(), f.heard.plays))
            .collect()
    }

    #[test]
    fn one_song_in_several_spellings_is_one_under_the_most_played_one() {
        let songs = [
            song("the placeholders", "DON'T  STOP", Some("Lorem"), 2),
            song("The Placeholders", "Don’t Stop", Some("Lorem"), 3),
            song("The Placeholders", "Don't Stop", Some("Best Of"), 1),
            song("ÉTÉ", "Don't Stop", None, 4),
            song("Été", "don't stop", None, 1),
        ];
        let mut reversed = songs;
        reversed.reverse();
        for songs in [songs, reversed] {
            let tally = tally(&songs);
            assert_eq!((tally.song_count(), tally.artist_count()), (2, 2));
            assert_eq!(
                named(&tally.top_songs(9)),
                [
                    ("Don’t Stop", "The Placeholders", 6),
                    ("Don't Stop", "ÉTÉ", 5)
                ]
            );
            assert_eq!(
                named(&tally.top_albums(9)),
                [
                    ("Lorem", "The Placeholders", 5),
                    ("Best Of", "The Placeholders", 1)
                ]
            );
            assert_eq!(
                named(&tally.top_artists(9)),
                [("The Placeholders", "", 6), ("ÉTÉ", "", 5)]
            );
            assert_eq!(tally.top_songs(1)[0].heard.milliseconds, 6000);
        }
    }

    #[test]
    fn equal_names_of_different_artists_stay_apart_and_ties_have_an_order() {
        let tally = tally(&[
            song("B", "Intro", Some("Greatest Hits"), 1),
            song("A", "Intro", Some("Greatest Hits"), 1),
            song("C", "Outro", None, 1),
        ]);
        assert_eq!(
            named(&tally.top_songs(2)),
            [("Intro", "A", 1), ("Intro", "B", 1)]
        );
        assert_eq!(tally.top_albums(9).len(), 2);
        assert_eq!(Tally::default().top_songs(3), []);
    }
}
