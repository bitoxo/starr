//! What a member's plays tell about their listening: the calendar they are
//! counted in ([`TimeZone`]) and the songs, albums and artists they add up
//! to ([`Tally`]).

use std::collections::HashMap;

use chrono::{DateTime, Datelike, NaiveDate};
use jiff::civil::{Date, Time};
use jiff::{Timestamp, tz::TimeZoneDatabase};

/// A song is a forgotten favourite from this many plays on, when none of
/// them is recent. The page names the number (`listening.figures.forgotten`).
pub const FORGOTTEN_MIN_PLAYS: u64 = 20;

/// Nothing counts as forgotten before this many different songs are recent.
/// With fewer, Starr hardly knows what was played lately: someone who brings
/// an old history and has just connected their music server may have played
/// the old favourites all along.
pub const FORGOTTEN_MIN_RECENT_SONGS: usize = 20;

/// A time zone by its IANA name, with its daylight saving and all changes of
/// the past.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TimeZone(jiff::tz::TimeZone);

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

/// One day on a local calendar; 23 or 25 hours where the clocks change.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LocalDay {
    pub year: i32,
    /// Unix seconds.
    pub from: i64,
    /// Unix seconds, not included.
    pub until: i64,
}

impl TimeZone {
    /// `None` for a name that is not in the IANA database Starr was built
    /// with.
    #[must_use]
    pub fn parse(name: &str) -> Option<Self> {
        // The bundled database, not the system's: the same answer on every
        // machine, and none is needed in the container.
        let zone = TimeZoneDatabase::bundled().get(name).ok()?;
        (!zone.is_unknown()).then_some(Self(zone))
    }

    /// The time from `from` up to and including `to` (Unix seconds), in order
    /// and without gaps: two or three spans a year.
    #[must_use]
    pub fn spans(&self, from: i64, to: i64) -> Vec<LocalSpan> {
        let end = to.saturating_add(1);
        let mut spans = Vec::new();
        let mut start = from;
        while start < end {
            let Ok(at) = Timestamp::from_second(start) else {
                return spans;
            };
            let offset_seconds = self.0.to_offset(at).seconds();
            // Some changes are only of the name or of what counts as daylight
            // saving.
            let until = self
                .0
                .following(at)
                .find(|change| change.offset().seconds() != offset_seconds)
                .map_or(end, |change| change.timestamp().as_second().min(end));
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

    /// The day `now` (Unix seconds) falls on, in every earlier year since
    /// `first_year`, the latest first. Only the very same date: on
    /// February 29 these are the leap years, and on February 28 or March 1
    /// nothing of a February 29 is included.
    #[must_use]
    pub fn this_day_before(&self, now: i64, first_year: i32) -> Vec<LocalDay> {
        let Ok(now) = Timestamp::from_second(now) else {
            return Vec::new();
        };
        let today = self.0.to_datetime(now).date();
        // Where the clocks skip midnight, the day starts after the gap.
        let start = |day: Date| {
            let midnight = self.0.to_timestamp(day.at(0, 0, 0, 0)).ok()?;
            Some(midnight.as_second())
        };
        (first_year..i32::from(today.year()))
            .rev()
            .filter_map(|year| {
                let day = Date::new(i16::try_from(year).ok()?, today.month(), today.day()).ok()?;
                Some(LocalDay {
                    year,
                    from: start(day)?,
                    until: start(day.tomorrow().ok()?)?,
                })
            })
            .collect()
    }

    /// The first stretch between two times of the day (minutes after
    /// midnight) that is not over at `now`, as Unix seconds, the end not
    /// included. It ends on the next day unless `end` is later than `start`,
    /// and is longer or shorter where the clocks change in it.
    #[must_use]
    pub fn next_between(&self, start: u16, end: u16, now: i64) -> Option<(i64, i64)> {
        let at = |day: Date, minutes: u16| {
            let hour = i8::try_from(minutes / 60).ok()?;
            let minute = i8::try_from(minutes % 60).ok()?;
            let time = Time::new(hour, minute, 0, 0).ok()?;
            Some(self.0.to_timestamp(day.to_datetime(time)).ok()?.as_second())
        };
        let today = self.0.to_datetime(Timestamp::from_second(now).ok()?).date();
        let mut day = today.yesterday().ok()?;
        // Yesterday's, today's, tomorrow's; one more where the clocks skip
        // the whole stretch.
        for _ in 0..4 {
            let next = day.tomorrow().ok()?;
            let last = if start < end { day } else { next };
            let (from, until) = (at(day, start)?, at(last, end)?);
            if from < until && now < until {
                return Some((from, until));
            }
            day = next;
        }
        None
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
    /// The `MusicBrainz` ID of the artist (or of whose song or album it is),
    /// where its songs name one and no other.
    pub artist_mbid: Option<String>,
    pub heard: Heard,
    /// Unix seconds.
    pub last_played_at: i64,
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
    /// The `MusicBrainz` ID of that artist, where the source sent it.
    pub artist_mbid: Option<&'a str>,
    pub title: &'a str,
    pub album: Option<&'a str>,
    pub heard: Heard,
    /// Unix seconds.
    pub last_played_at: i64,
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
        self.songs.add(&artist, song.title, song.artist, &song);
        if let Some(album) = song.album {
            self.albums.add(&artist, album, song.artist, &song);
        }
        self.artists.add("", song.artist, "", &song);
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
        self.songs.top(limit, by_plays, |_| true)
    }

    /// The `limit` songs played most often among those with at least
    /// [`FORGOTTEN_MIN_PLAYS`] plays and none from `since` on. None at all
    /// with fewer than [`FORGOTTEN_MIN_RECENT_SONGS`] songs since then.
    #[must_use]
    pub fn forgotten_songs(&self, since: i64, limit: usize) -> Vec<Favourite> {
        let recent = |group: &Group| group.last_played_at >= since;
        let recent_songs = self.songs.0.values().filter(|group| recent(group));
        if recent_songs.take(FORGOTTEN_MIN_RECENT_SONGS).count() < FORGOTTEN_MIN_RECENT_SONGS {
            return Vec::new();
        }
        self.songs.top(limit, by_plays, |group| {
            group.heard.plays >= FORGOTTEN_MIN_PLAYS && !recent(group)
        })
    }

    #[must_use]
    pub fn top_albums(&self, limit: usize) -> Vec<Favourite> {
        self.albums.top(limit, by_plays, |_| true)
    }

    #[must_use]
    pub fn top_artists(&self, limit: usize) -> Vec<Favourite> {
        self.artists.top(limit, by_plays, |_| true)
    }

    /// The `limit` artists heard for the longest time, without those of
    /// whom no time is known.
    #[must_use]
    pub fn longest_artists(&self, limit: usize) -> Vec<Favourite> {
        self.artists
            .top(limit, by_time, |group| group.heard.milliseconds > 0)
    }
}

pub(crate) struct Group {
    pub(crate) name: String,
    artist: String,
    pub(crate) artist_mbid: ArtistId,
    /// Plays of the description whose spelling is shown.
    spelling_plays: u64,
    pub(crate) heard: Heard,
    pub(crate) last_played_at: i64,
}

/// The `MusicBrainz` ID the songs of a group give their artist.
pub(crate) enum ArtistId {
    Unknown,
    One(String),
    /// Songs name different artists: no ID rather than a wrong one.
    Several,
}

impl ArtistId {
    fn add(&mut self, mbid: Option<&str>) {
        let Some(mbid) = mbid else { return };
        match self {
            Self::Unknown => *self = Self::One(mbid.to_owned()),
            Self::One(known) if known != mbid => *self = Self::Several,
            Self::One(_) | Self::Several => {}
        }
    }

    fn known(&self) -> Option<String> {
        match self {
            Self::One(mbid) => Some(mbid.clone()),
            Self::Unknown | Self::Several => None,
        }
    }
}

fn by_plays(heard: Heard) -> (u64, u64) {
    (heard.plays, heard.milliseconds)
}

fn by_time(heard: Heard) -> (u64, u64) {
    (heard.milliseconds, heard.plays)
}

#[derive(Default)]
pub(crate) struct Groups(pub(crate) HashMap<String, Group>);

impl Groups {
    /// `within`: the [`reading`] that tells equal names apart.
    pub(crate) fn add(&mut self, within: &str, name: &str, artist: &str, song: &DescribedSong<'_>) {
        let heard = song.heard;
        let mut key = reading(name);
        key.push('\n');
        key.push_str(within);
        let group = self.0.entry(key).or_insert_with(|| Group {
            name: name.to_owned(),
            artist: artist.to_owned(),
            artist_mbid: ArtistId::Unknown,
            spelling_plays: heard.plays,
            heard: Heard::default(),
            last_played_at: song.last_played_at,
        });
        group.heard.add(heard);
        group.artist_mbid.add(song.artist_mbid);
        group.last_played_at = group.last_played_at.max(song.last_played_at);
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

    /// The first `limit` groups that are `wanted`, the one with the highest
    /// `rank` first.
    fn top(
        &self,
        limit: usize,
        rank: fn(Heard) -> (u64, u64),
        wanted: impl Fn(&Group) -> bool,
    ) -> Vec<Favourite> {
        let mut groups: Vec<&Group> = self.0.values().filter(|group| wanted(group)).collect();
        let order = |a: &&Group, b: &&Group| {
            rank(b.heard)
                .cmp(&rank(a.heard))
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
                artist_mbid: group.artist_mbid.known(),
                heard: group.heard,
                last_played_at: group.last_played_at,
            })
            .collect()
    }
}

/// How a name reads: the same for upper and lower case, for any amount of
/// white space, and for straight and typographic apostrophes, quotes and
/// hyphens.
#[must_use]
pub fn reading(name: &str) -> String {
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
        let mut zones = 0;
        for name in TimeZoneDatabase::bundled().available() {
            let name = name.as_str();
            let Some(zone) = TimeZone::parse(name) else {
                assert_eq!(name, "Etc/Unknown");
                continue;
            };
            zones += 1;
            let spans = zone.spans(from, to);
            assert_eq!(spans.first().unwrap().from, from, "{name}");
            assert_eq!(spans.last().unwrap().until, to + 1, "{name}");
            for pair in spans.windows(2) {
                assert_eq!(pair[0].until, pair[1].from, "{name}");
            }
            for span in &spans {
                let inside = (span.from..span.until).step_by(37 * 3600);
                for at in inside.chain([span.until - 1]) {
                    let at = Timestamp::from_second(at).unwrap();
                    assert_eq!(
                        i32::from(zone.0.to_datetime(at).year()),
                        span.year,
                        "{name} {at}"
                    );
                    assert_eq!(
                        zone.0.to_offset(at).seconds(),
                        span.offset_seconds,
                        "{name} {at}"
                    );
                }
            }
        }
        assert!(zones > 400, "{zones}");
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

    fn days(zone: &str, now: &str, since: i32) -> Vec<(i32, String, i64)> {
        TimeZone::parse(zone)
            .unwrap()
            .this_day_before(unix(now), since)
            .into_iter()
            .map(|day| {
                let from = DateTime::from_timestamp(day.from, 0).unwrap();
                let hours = (day.until - day.from) / 3600;
                (day.year, from.format("%m-%d %H:%M").to_string(), hours)
            })
            .collect()
    }

    #[test]
    fn this_day_is_the_members_own_and_as_long_as_the_clocks_make_it() {
        // Just after midnight on New Year's Day in Vienna, still 2025 in UTC.
        let new_year = "2025-12-31T23:00:00Z";
        assert_eq!(
            days("Europe/Vienna", new_year, 2024),
            [
                (2025, "12-31 23:00".to_owned(), 24),
                (2024, "12-31 23:00".to_owned(), 24)
            ]
        );
        assert_eq!(
            days("UTC", new_year, 2024),
            [(2024, "12-31 00:00".to_owned(), 24)]
        );
        // March 29 and October 25 were the Sundays of the change in 2020.
        assert_eq!(
            days("Europe/Vienna", "2021-03-29T12:00:00Z", 2020),
            [(2020, "03-28 23:00".to_owned(), 23)]
        );
        assert_eq!(
            days("Europe/Vienna", "2021-10-25T12:00:00Z", 2020),
            [(2020, "10-24 22:00".to_owned(), 25)]
        );
        // In Beirut the clocks went from 0:00 to 1:00 that day.
        assert_eq!(
            days("Asia/Beirut", "2021-03-29T12:00:00Z", 2020),
            [(2020, "03-28 22:00".to_owned(), 23)]
        );
        // Samoa left out December 30, 2011.
        assert_eq!(
            days("Pacific/Apia", "2012-12-29T12:00:00Z", 2011),
            [(2011, "12-30 10:00".to_owned(), 0)]
        );
        assert_eq!(days("UTC", "2021-05-05T12:00:00Z", 2021), []);
    }

    #[test]
    fn february_29_is_only_itself() {
        let years = |now| -> Vec<(i32, String)> {
            days("UTC", now, 2019)
                .into_iter()
                .map(|(year, from, _)| (year, from))
                .collect()
        };
        let on = |day: &str, years: &[i32]| -> Vec<(i32, String)> {
            years.iter().map(|y| (*y, format!("{day} 00:00"))).collect()
        };
        assert_eq!(years("2028-02-29T12:00:00Z"), on("02-29", &[2024, 2020]));
        assert_eq!(
            years("2023-02-28T12:00:00Z"),
            on("02-28", &[2022, 2021, 2020, 2019])
        );
        assert_eq!(
            years("2023-03-01T12:00:00Z"),
            on("03-01", &[2022, 2021, 2020, 2019])
        );
    }

    fn song<'a>(
        artist: &'a str,
        title: &'a str,
        album: Option<&'a str>,
        plays: u64,
    ) -> DescribedSong<'a> {
        DescribedSong {
            artist,
            artist_mbid: None,
            title,
            album,
            heard: Heard {
                plays,
                milliseconds: plays * 1000,
            },
            last_played_at: 0,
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
    fn a_favourite_is_forgotten_when_no_spelling_of_it_was_played_lately() {
        let last = |song: DescribedSong<'static>, last_played_at| DescribedSong {
            last_played_at,
            ..song
        };
        let old = [
            last(song("A", "Often", None, 30), 10),
            last(song("a", "OFTEN", None, 5), 90),
            last(song("A", "Just enough", None, 12), 50),
            last(song("A", "just enough", None, 8), 99),
            last(song("A", "Too seldom", None, 19), 10),
            last(song("A", "Came back", None, 40), 10),
        ];
        let mut songs = old.to_vec();
        songs.push(last(song("A", "came back", None, 1), 100));
        let titles: Vec<String> = (1..FORGOTTEN_MIN_RECENT_SONGS)
            .map(|n| format!("New {n}"))
            .collect();
        for title in &titles {
            // Too little since 100 to tell what is forgotten.
            assert_eq!(tally(&songs).forgotten_songs(100, 9), []);
            songs.push(DescribedSong {
                last_played_at: 100,
                ..song("B", title, None, 1)
            });
        }
        let forgotten = tally(&songs).forgotten_songs(100, 9);
        assert_eq!(
            named(&forgotten),
            [("Often", "A", 35), ("Just enough", "A", 20)]
        );
        assert_eq!(forgotten[0].last_played_at, 90);
        assert_eq!(tally(&songs).forgotten_songs(100, 1).len(), 1);
    }

    #[test]
    fn artists_by_time_leave_out_those_without_a_known_time() {
        let mut untimed = song("B", "X", None, 9);
        untimed.heard.milliseconds = 0;
        let mut long = song("C", "Y", None, 1);
        long.heard.milliseconds = 60_000;
        let tally = tally(&[song("A", "X", None, 5), untimed, long]);
        assert_eq!(
            named(&tally.longest_artists(9)),
            [("C", "", 1), ("A", "", 5)]
        );
        assert_eq!(tally.longest_artists(1).len(), 1);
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

    #[test]
    fn an_artist_has_the_id_its_songs_name_and_none_where_they_disagree() {
        let with = |mbid, song: DescribedSong<'static>| DescribedSong {
            artist_mbid: Some(mbid),
            ..song
        };
        let tally = tally(&[
            song("The Placeholders", "One", Some("Lorem"), 3),
            with("a1", song("the placeholders", "Two", Some("Lorem"), 2)),
            with("a1", song("The Placeholders", "One", Some("Lorem"), 1)),
            // Two artists of one name.
            with("b1", song("Twins", "Left", None, 2)),
            with("b2", song("Twins", "Right", None, 1)),
            song("Nobody Knows", "Quiet", None, 1),
        ]);
        let ids = |favourites: Vec<Favourite>| -> Vec<(String, Option<String>)> {
            favourites
                .into_iter()
                .map(|f| (f.name, f.artist_mbid))
                .collect()
        };
        let id = |name: &str, mbid: Option<&str>| (name.to_owned(), mbid.map(str::to_owned));
        assert_eq!(
            ids(tally.top_artists(9)),
            [
                id("The Placeholders", Some("a1")),
                id("Twins", None),
                id("Nobody Knows", None)
            ]
        );
        assert_eq!(
            ids(tally.top_songs(9)),
            [
                id("One", Some("a1")),
                id("Left", Some("b1")),
                id("Two", Some("a1")),
                id("Quiet", None),
                id("Right", Some("b2"))
            ]
        );
        assert_eq!(ids(tally.top_albums(9)), [id("Lorem", Some("a1"))]);
    }
}
