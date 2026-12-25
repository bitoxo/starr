//! From a listening history to artists a member can follow: which artists
//! they play often ([`often_heard`]) and which `MusicBrainz` artist each of
//! them is ([`settled`], [`judge`]).
//!
//! An artist here is one of "Your listening" (`crate::listening`): the first
//! of the single artists where the source lists them, else the credit. Only a
//! "feat." and what follows is taken off ([`without_guests`]). "A & B" stays
//! one name: whether that is a duo or two artists the credit does not tell,
//! so it is matched as a whole or shown to the member.
//!
//! Following the wrong artist asks for the wrong albums. So two artists of
//! one name are never told apart by guessing: the member picks.

use chrono::{DateTime, TimeDelta, Utc};
use uuid::Uuid;

use crate::catalog::VARIOUS_ARTISTS;
use crate::listening::{ArtistId, DescribedSong, Groups, Heard, reading};
use crate::matching::without_guests;

/// An artist is offered from this much time heard in all …
pub const MIN_TOTAL_MS: u64 = 5 * 60 * 60 * 1000;

/// … or from this much within the last [`RECENT_MONTHS`].
pub const MIN_RECENT_MS: u64 = 60 * 60 * 1000;

pub const RECENT_MONTHS: u32 = 15;

/// The most artists offered.
pub const MAX_ARTISTS: usize = 200;

/// A search result is taken without asking from this score (0 to 100) on.
pub const MIN_SCORE: u8 = 95;

/// The most artists a member is asked to pick from.
pub const MAX_CANDIDATES: usize = 10;

/// An artist a member plays often.
#[derive(Clone, PartialEq, Eq)]
pub struct HeardArtist {
    /// How the name reads: the same for all its spellings.
    pub key: String,
    /// The spelling played most.
    pub name: String,
    pub sent: SentId,
    pub heard: Heard,
    /// Unix seconds.
    pub last_played_at: i64,
}

/// Names no artist: what a member listens to stays out of logs.
impl std::fmt::Debug for HeardArtist {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "HeardArtist({:?})", self.heard)
    }
}

/// The `MusicBrainz` ID the plays came with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SentId {
    Unknown,
    One(Uuid),
    /// Plays under this name belong to different artists.
    Several,
}

/// An artist `MusicBrainz` finds for a name, with what tells it apart from
/// others called the same.
#[derive(Clone, PartialEq, Eq)]
pub struct ArtistHit {
    pub mbid: Uuid,
    pub name: String,
    /// How well it fits, 0 to 100.
    pub score: u8,
    pub disambiguation: Option<String>,
    /// ISO 3166-1 code.
    pub country: Option<String>,
    /// "Person", "Group", "Orchestra", …
    pub kind: Option<String>,
}

/// Names no artist, like [`HeardArtist`].
impl std::fmt::Debug for ArtistHit {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "ArtistHit({})", self.score)
    }
}

/// How long the answer to a search is remembered (the response cache).
const REMEMBERED: TimeDelta = TimeDelta::days(1);

/// What is stored about a name in a member's plays.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Known {
    pub matched: Option<StoredMatch>,
    /// When it was last searched for on behalf of this member.
    pub searched_at: Option<DateTime<Utc>>,
}

impl Known {
    /// Whether the remembered answer is one to a search for this member. The
    /// memory is shared: without this, an answer to somebody else's search
    /// would tell the member what others play.
    #[must_use]
    pub fn asked_lately(&self, now: DateTime<Utc>) -> bool {
        self.searched_at.is_some_and(|at| now - at < REMEMBERED)
    }
}

/// Which artist a name stands for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StoredMatch {
    /// The only artist a search found under this name.
    Found(Uuid),
    /// Picked by the member.
    Picked(Uuid),
    /// "None of these", says the member.
    Dismissed,
}

/// What is known about an artist without asking anybody.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Settled {
    Matched(Uuid),
    Dismissed,
    /// To be searched for.
    Open,
}

/// What a search says about a name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Judgement {
    Match(Uuid),
    /// The member has to pick, the likeliest first.
    Unclear(Vec<ArtistHit>),
    NotFound,
}

/// The artists heard for long enough, the longest first. `all` is the whole
/// history, `recent` its last [`RECENT_MONTHS`].
#[must_use]
pub fn often_heard<'a>(
    all: impl IntoIterator<Item = DescribedSong<'a>>,
    recent: impl IntoIterator<Item = DescribedSong<'a>>,
) -> Vec<HeardArtist> {
    let recent = by_artist(recent);
    let mut artists: Vec<HeardArtist> = by_artist(all)
        .0
        .into_iter()
        .filter(|(key, group)| {
            let lately = recent.0.get(key).map_or(0, |g| g.heard.milliseconds);
            group.heard.milliseconds >= MIN_TOTAL_MS || lately >= MIN_RECENT_MS
        })
        .map(|(_, group)| HeardArtist {
            key: reading(&group.name),
            name: group.name,
            sent: match group.artist_mbid {
                ArtistId::Unknown => SentId::Unknown,
                ArtistId::One(id) => Uuid::parse_str(&id).map_or(SentId::Unknown, SentId::One),
                ArtistId::Several => SentId::Several,
            },
            heard: group.heard,
            last_played_at: group.last_played_at,
        })
        .collect();
    artists.sort_unstable_by(|a, b| {
        let rank = |artist: &HeardArtist| (artist.heard.milliseconds, artist.heard.plays);
        rank(b).cmp(&rank(a)).then_with(|| a.key.cmp(&b.key))
    });
    artists.truncate(MAX_ARTISTS);
    artists
}

fn by_artist<'a>(songs: impl IntoIterator<Item = DescribedSong<'a>>) -> Groups {
    let various = VARIOUS_ARTISTS.to_string();
    let mut groups = Groups::default();
    for mut song in songs {
        let Some(name) = without_guests(song.artist) else {
            continue;
        };
        // An ID of "A feat. B" need not be A's.
        if name != song.artist.trim() || song.artist_mbid == Some(&various) {
            song.artist_mbid = None;
        }
        groups.add("", name, "", &song);
    }
    groups
}

/// Which artist this is as far as Starr knows: what the member said, then
/// the ID the plays came with, then what a search found. That last one does
/// not hold once plays of several artists turn out to be under the name.
#[must_use]
pub fn settled(sent: SentId, stored: Option<StoredMatch>) -> Settled {
    match (stored, sent) {
        (Some(StoredMatch::Dismissed), _) => Settled::Dismissed,
        (Some(StoredMatch::Picked(id)), _)
        | (_, SentId::One(id))
        | (Some(StoredMatch::Found(id)), SentId::Unknown) => Settled::Matched(id),
        (None, SentId::Unknown) | (_, SentId::Several) => Settled::Open,
    }
}

/// What the search results for `artist` mean. One is taken without asking
/// only if it alone has exactly this name and fits with at least
/// [`MIN_SCORE`], and the plays do not say that there are several.
#[must_use]
pub fn judge(artist: &HeardArtist, mut hits: Vec<ArtistHit>) -> Judgement {
    let exact = |hit: &ArtistHit| reading(&hit.name) == artist.key;
    let mut same_name = hits.iter().filter(|hit| exact(hit));
    if let (Some(only), None) = (same_name.next(), same_name.next())
        && only.score >= MIN_SCORE
        && artist.sent != SentId::Several
    {
        return Judgement::Match(only.mbid);
    }
    if hits.is_empty() {
        return Judgement::NotFound;
    }
    hits.sort_by_key(|hit| std::cmp::Reverse((exact(hit), hit.score)));
    hits.truncate(MAX_CANDIDATES);
    Judgement::Unclear(hits)
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: Uuid = Uuid::from_u128(0xa);
    const B: Uuid = Uuid::from_u128(0xb);
    const HOUR: u64 = 60 * 60 * 1000;

    fn song(artist: &str, milliseconds: u64) -> DescribedSong<'_> {
        DescribedSong {
            artist,
            artist_mbid: None,
            title: "Blank Page",
            album: None,
            heard: Heard {
                plays: 1,
                milliseconds,
            },
            last_played_at: 0,
        }
    }

    fn names(artists: &[HeardArtist]) -> Vec<&str> {
        artists.iter().map(|artist| &*artist.name).collect()
    }

    fn heard(name: &str, sent: SentId) -> HeardArtist {
        HeardArtist {
            key: reading(name),
            name: name.to_owned(),
            sent,
            heard: Heard::default(),
            last_played_at: 0,
        }
    }

    fn hit(mbid: Uuid, name: &str, score: u8) -> ArtistHit {
        ArtistHit {
            mbid,
            name: name.to_owned(),
            score,
            disambiguation: None,
            country: None,
            kind: None,
        }
    }

    #[test]
    fn five_hours_in_all_or_one_lately_are_enough() {
        let all = [
            song("Five Hours", 5 * HOUR),
            song("Almost Five", 5 * HOUR - 1),
            song("One Lately", HOUR),
            song("Almost One Lately", HOUR),
        ];
        let recent = [
            song("One Lately", HOUR),
            song("Almost One Lately", HOUR - 1),
        ];
        assert_eq!(
            names(&often_heard(all, recent)),
            ["Five Hours", "One Lately"]
        );
    }

    #[test]
    fn the_longest_heard_come_first_and_no_more_than_the_limit() {
        let many: Vec<String> = (0..=MAX_ARTISTS).map(|i| format!("Artist {i}")).collect();
        let all = many
            .iter()
            .zip(5..)
            .map(|(name, hours)| song(name, hours * HOUR));
        let artists = often_heard(all, []);
        assert_eq!(artists.len(), MAX_ARTISTS);
        assert_eq!(artists[0].name, "Artist 200");
        assert_eq!(artists[199].name, "Artist 1");
    }

    #[test]
    fn spellings_and_songs_with_guests_add_up() {
        let all = [
            song("The Placeholders", 2 * HOUR),
            song("the  placeholders", HOUR),
            song("The Placeholders feat. Guest", HOUR),
            song("The Placeholders ft. A & B", HOUR),
        ];
        let artists = often_heard(all, []);
        assert_eq!(names(&artists), ["The Placeholders"]);
        assert_eq!(artists[0].heard.plays, 4);
    }

    #[test]
    fn a_joined_credit_stays_one_name() {
        let all = [
            song("Blank & Page", 6 * HOUR),
            song("Blank", 5 * HOUR),
            song("Blank & Page feat. Guest", HOUR),
        ];
        let artists = often_heard(all, []);
        assert_eq!(names(&artists), ["Blank & Page", "Blank"]);
        assert_eq!(artists[0].heard.milliseconds, 7 * HOUR);
    }

    #[test]
    fn various_artists_are_nobody() {
        let all = [
            song("Various Artists", 9 * HOUR),
            song("Unknown Artist", 9 * HOUR),
        ];
        assert_eq!(often_heard(all, []), []);
    }

    #[test]
    fn ids_of_the_plays_count_unless_they_conflict() {
        let (a, b, various) = (A.to_string(), B.to_string(), VARIOUS_ARTISTS.to_string());
        let with = |artist, id| DescribedSong {
            artist_mbid: Some(id),
            ..song(artist, 5 * HOUR)
        };
        let all = [
            with("One", &a),
            song("One", HOUR),
            with("Two", &a),
            with("Two", &b),
            // It may be the guest's.
            with("Host feat. Guest", &a),
            with("Sampler", &various),
            with("Broken", "x"),
        ];
        let mut sent: Vec<_> = often_heard(all, [])
            .into_iter()
            .map(|artist| (artist.name, artist.sent))
            .collect();
        sent.sort_by(|a, b| a.0.cmp(&b.0));
        let expected = [
            ("Broken", SentId::Unknown),
            ("Host", SentId::Unknown),
            ("One", SentId::One(A)),
            ("Sampler", SentId::Unknown),
            ("Two", SentId::Several),
        ];
        assert_eq!(sent, expected.map(|(name, id)| (name.to_owned(), id)));
    }

    #[test]
    fn the_member_s_word_goes_before_the_plays_and_those_before_a_search() {
        use StoredMatch::{Dismissed, Found, Picked};
        for (sent, stored, expected) in [
            (SentId::Unknown, None, Settled::Open),
            (SentId::One(A), None, Settled::Matched(A)),
            (SentId::Several, None, Settled::Open),
            (SentId::Unknown, Some(Found(B)), Settled::Matched(B)),
            (SentId::One(A), Some(Found(B)), Settled::Matched(A)),
            (SentId::Several, Some(Found(B)), Settled::Open),
            (SentId::Unknown, Some(Picked(B)), Settled::Matched(B)),
            (SentId::One(A), Some(Picked(B)), Settled::Matched(B)),
            (SentId::Several, Some(Picked(B)), Settled::Matched(B)),
            (SentId::Unknown, Some(Dismissed), Settled::Dismissed),
            (SentId::One(A), Some(Dismissed), Settled::Dismissed),
        ] {
            assert_eq!(settled(sent, stored), expected, "{sent:?} {stored:?}");
        }
    }

    #[test]
    fn the_only_artist_of_that_name_is_taken() {
        let artist = heard("Blank’s Band", SentId::Unknown);
        let hits = vec![
            hit(B, "Blank's Tribute Band", 99),
            hit(A, "BLANK'S BAND", 95),
        ];
        assert_eq!(judge(&artist, hits), Judgement::Match(A));
    }

    #[test]
    fn whatever_is_not_certain_is_the_member_s_to_pick() {
        let artist = heard("Blank", SentId::Unknown);
        // Two of the same name, however far apart their scores are.
        let twins = vec![
            hit(A, "Blank", 100),
            hit(Uuid::nil(), "Blank Page", 90),
            hit(B, "blank", 20),
        ];
        let Judgement::Unclear(candidates) = judge(&artist, twins) else {
            panic!("two artists of one name");
        };
        let ids: Vec<Uuid> = candidates.iter().map(|hit| hit.mbid).collect();
        assert_eq!(ids, [A, B, Uuid::nil()], "those of that name first");

        let one = |name, score| vec![hit(A, name, score)];
        for (artist, hits) in [
            (&artist, one("Blank", 94)),
            (&artist, one("The Blank", 100)),
            (&heard("Blank", SentId::Several), one("Blank", 100)),
            (&heard("Blank & Page", SentId::Unknown), one("Blank", 100)),
        ] {
            assert_eq!(judge(artist, hits.clone()), Judgement::Unclear(hits));
        }
        assert_eq!(judge(&artist, Vec::new()), Judgement::NotFound);
    }

    #[test]
    fn debug_output_names_no_artist() {
        let shown = format!(
            "{:?} {:?}",
            heard("Secret", SentId::Unknown),
            hit(A, "Secret", 1)
        );
        assert!(!shown.contains("Secret"), "{shown}");
    }
}
