//! What a member says about artists, from the statement to the playlists in
//! their account.

use std::collections::{BTreeMap, HashSet};

use starr_db::mix_statements::{MixStatement, StatementKind};
use starr_db::mixes::{MixView, TargetState};

use super::*;

/// Minutes after [`FRIDAY`].
fn after(minutes: i64) -> DateTime<Utc> {
    at(FRIDAY) + TimeDelta::minutes(minutes)
}

/// The playlists by family: title and tracks. A track is called `T4-2`: the
/// second of artist 4.
type Playlists = BTreeMap<String, (String, Vec<String>)>;

fn by(artist: i64) -> impl Fn(&String) -> bool {
    let start = format!("T{artist}-");
    move |track| track.starts_with(&start)
}

fn without(playlists: &Playlists, artist: i64) -> Playlists {
    let mut left = playlists.clone();
    for (_, tracks) in left.values_mut() {
        tracks.retain(|track| !by(artist)(track));
    }
    left
}

impl World {
    /// Mixes of these families and no others.
    async fn only(&self, families: &[Family]) {
        self.on_with(FRIDAY, families).await;
        let others = Family::ALL
            .iter()
            .filter(|family| !families.contains(family));
        let others: Vec<&str> = others.map(|family| family.as_str()).collect();
        let off = self.db.set_mix_family(self.mia, &others, false, at(FRIDAY));
        assert!(off.await.unwrap());
    }

    async fn say(&self, kind: StatementKind, artist: i64, minute: i64) -> MixStatement {
        let (key, name) = (
            format!(r#"["artist {artist}"]"#),
            format!("Artist {artist}"),
        );
        let said = self
            .db
            .state_about_artist(self.mia, kind, &key, &name, after(minute));
        said.await.unwrap().0
    }

    async fn take_back(&self, statement: &MixStatement, minute: i64) {
        let taken = self
            .db
            .take_back_statement(self.mia, statement.id, after(minute));
        assert_eq!(taken.await.unwrap(), Some(statement.kind));
    }

    /// Look at the mixes and write what changed; what was built.
    async fn settle(&self, minute: i64) -> [u64; 3] {
        let counts = self.build_at(&after(minute).to_rfc3339()).await;
        let report = self.write_later().await;
        assert_eq!(report.counter("playlists_let_go"), None, "{report:?}");
        counts
    }

    pub(crate) async fn mix(&self, family: Family) -> MixView {
        let views = self.db.mix_views(self.mia).await.unwrap();
        let mut views = views.into_iter();
        views.find(|view| view.family == family.as_str()).unwrap()
    }

    /// What is on the music server.
    async fn playlists(&self) -> Playlists {
        let views = self.db.mix_views(self.mia).await.unwrap();
        let state = self.fake.state();
        let found = views.into_iter().filter(|view| view.in_app).map(|view| {
            let name = view.written_name.unwrap();
            let mut named = state.playlists.iter().filter(|p| p.name == name);
            let (Some(playlist), None) = (named.next(), named.next()) else {
                panic!("not one playlist of the name");
            };
            (view.family, (name, playlist.tracks.clone()))
        });
        found.collect()
    }
}

const KINDS: [Family; 4] = [
    Family::OnRepeat,
    Family::YourDay,
    Family::YourMix(Slot::ALL[0]),
    Family::AroundArtist,
];

/// Mia's four mixes, in her account.
async fn at_home() -> (World, Playlists) {
    let w = heard_together(memory().await).await;
    w.only(&KINDS).await;
    assert_eq!(w.settle(0).await, [4, 0, 0]);
    let playlists = w.playlists().await;
    assert_eq!(playlists.len(), 4);
    (w, playlists)
}

/// The artist one mix is around, by its title.
fn lead(playlists: &Playlists) -> i64 {
    let (title, _) = &playlists["around_artist"];
    title
        .strip_prefix("Around Artist ")
        .unwrap()
        .parse()
        .unwrap()
}

/// One in "On repeat" and the most of the other mixes, but not the lead of
/// "Around an artist".
fn a_guest(playlists: &Playlists) -> i64 {
    let lead = lead(playlists);
    let has = |family: &str, artist| playlists[family].1.iter().any(by(artist));
    let mixes = |artist: &i64| {
        playlists
            .keys()
            .filter(|family| has(family, *artist))
            .count()
    };
    (0..30)
        .filter(|artist| *artist != lead && has("on_repeat", *artist))
        .max_by_key(mixes)
        .unwrap()
}

/// Whether a title of "Your mixes" names the artist.
fn is_named(title: &str, artist: i64) -> bool {
    let name = format!("Artist {artist}");
    let names = title.strip_suffix(" and more").unwrap_or(title);
    names.split(", ").any(|known| known == name)
}

/// Their tracks go from every playlist at once, and nothing else changes;
/// taken back, all is as it was. The next edition is a full one without
/// them.
#[tokio::test]
async fn an_unwanted_artist_leaves_every_mix_at_once() {
    let (w, before) = at_home().await;
    let artist = a_guest(&before);
    let not = w.say(StatementKind::NotArtist, artist, 10).await;
    assert!(w.due(&after(10).to_rfc3339()).await);
    let mut shorter = without(&before, artist);
    let had =
        |family: &String| shorter[family] != before[family] || is_named(&before[family].0, artist);
    let changed = before.keys().filter(|family| had(family)).count() as u64;
    assert_eq!(w.settle(10).await, [changed, 0, 0]);

    let now = w.playlists().await;
    // "Your mixes" can be named after them.
    let title = &mut shorter.get_mut("your_mix_1").unwrap().0;
    assert!(!is_named(&now["your_mix_1"].0, artist));
    title.clone_from(&now["your_mix_1"].0);
    assert_eq!(now, shorter);
    let family = Family::YourMix(Slot::ALL[0]);
    let view = w.mix(family).await;
    assert_eq!(view.edition.unwrap().built_at, at(FRIDAY));

    // Looked at again, there is nothing to do.
    let editions = w.editions(family).await;
    assert_eq!(w.settle(11).await, [0, 0, 0]);
    assert_eq!(w.editions(family).await, editions);

    w.take_back(&not, 12).await;
    assert_eq!(w.settle(12).await, [changed, 0, 0]);
    assert_eq!(w.playlists().await, before);

    w.say(StatementKind::NotArtist, artist, 13).await;
    w.settle(13).await;
    // Saturday evening: "Your day" and "Your mixes" are renewed.
    w.settle(24 * 60).await;
    let next = w.playlists().await;
    for (family, (_, tracks)) in &next {
        assert!(!tracks.iter().any(by(artist)), "{family}");
        let had = &shorter[family].1;
        if ["your_day", "your_mix_1"].contains(&family.as_str()) {
            assert!(tracks.len() >= 20 && tracks != had, "{family}");
            // Of what was in the full one, not of the short one, a third.
            let full = &before[family].1;
            let again = tracks.iter().filter(|track| full.contains(track)).count();
            assert!(again * 3 <= tracks.len(), "{family}: {again}");
        } else {
            assert_eq!(tracks, had, "{family}");
        }
    }
}

/// The mix around an artist who is unwanted is around another one at once.
#[tokio::test]
async fn around_an_unwanted_artist_there_is_another_mix_at_once() {
    let (w, before) = at_home().await;
    let first = lead(&before);
    let not = w.say(StatementKind::NotArtist, first, 10).await;
    w.settle(10).await;
    let now = w.playlists().await;
    let second = lead(&now);
    assert_ne!(second, first);
    let (_, tracks) = &now["around_artist"];
    assert!(tracks.len() >= 20 && !tracks.iter().any(by(first)));

    // So is the next, and all of it can be taken back in any order.
    let also = w.say(StatementKind::NotArtist, second, 11).await;
    w.settle(11).await;
    let third = w.playlists().await;
    assert!(![first, second].contains(&lead(&third)));
    w.take_back(&not, 12).await;
    w.settle(12).await;
    let back = w.playlists().await;
    assert_eq!(
        back["around_artist"],
        without(&before, second)["around_artist"]
    );
    w.take_back(&also, 13).await;
    w.settle(13).await;
    assert_eq!(w.playlists().await, before);
}

/// One request of the write fails, whether or not the server did it: the
/// playlist is finished later and never taken for changed by the member, also
/// if they took the statement back by then.
#[tokio::test]
async fn an_interrupted_shortening_is_no_change_of_the_members() {
    for (method, path) in [
        ("POST", "/tracks"),
        ("DELETE", "/tracks"),
        ("GET", "/tracks"),
    ] {
        for applied in [false, true] {
            for undo in [false, true] {
                let what = format!("{method} {path} {applied} {undo}");
                let w = heard(memory().await, 2).await;
                w.only(&[Family::OnRepeat]).await;
                let all = ["T0-0", "T1-0", "T2-0", "T3-0", "T4-0", "T5-0", "T1-1"];
                let left = ["T0-0", "T2-0", "T3-0", "T4-0", "T5-0"];
                w.build_about(REPEAT, &all, 1).await;
                w.write_later().await;
                let not = w.say(StatementKind::NotArtist, 1, 10).await;
                w.build_at(&after(10).to_rfc3339()).await;
                w.fail(method, path, applied);
                w.write_later().await;
                assert!(w.fake.state().faults.is_empty(), "{what}");
                if undo {
                    w.take_back(&not, 11).await;
                    w.build_at(&after(11).to_rfc3339()).await;
                }
                w.write_later().await;
                let expected = if undo { &all[..] } else { &left[..] };
                assert_eq!(w.fake.state().playlists[0].tracks, expected, "{what}");
                assert_eq!(w.fake.state().playlists.len(), 1, "{what}");
                assert_eq!(w.mix(Family::OnRepeat).await.state, TargetState::Kept);
            }
        }
    }
}

const REPEAT: &str = r#"{"on_repeat":{"since":0,"plays":9}}"#;

/// A playlist the member changed stays theirs, unwanted artist or not.
#[tokio::test]
async fn a_playlist_the_member_changed_is_not_shortened() {
    let (w, before) = at_home().await;
    let artist = a_guest(&before);
    let title = &before["on_repeat"].0;
    let edited = {
        let mut state = w.fake.state();
        let mut playlists = state.playlists.iter_mut();
        let playlist = playlists.find(|p| p.name == *title).unwrap();
        playlist.tracks.swap(0, 1);
        playlist.clone()
    };
    w.say(StatementKind::NotArtist, artist, 10).await;
    w.build_at(&after(10).to_rfc3339()).await;
    let report = w.write_later().await;
    assert_eq!(report.counter("playlists_let_go"), Some(1));
    assert!(w.fake.state().playlists.contains(&edited));
    assert_eq!(w.mix(Family::OnRepeat).await.state, TargetState::LetGo);
}

/// With hardly anything left another mix takes its place at once.
#[tokio::test]
async fn a_mix_with_too_little_left_is_made_anew() {
    let w = heard_together(memory().await).await;
    w.only(&[Family::OnRepeat]).await;
    let four = ["T0-0", "T0-1", "T1-0", "T2-0", "T0-2", "T3-0", "T4-0"];
    w.build_about(REPEAT, &four, 1).await;
    w.write_later().await;
    let not = w.say(StatementKind::NotArtist, 0, 10).await;
    assert_eq!(w.settle(10).await, [1, 0, 0]);
    let (_, tracks) = &w.playlists().await["on_repeat"];
    assert!(tracks.len() >= 20 && !tracks.iter().any(by(0)));
    assert_eq!(w.settle(11).await, [0, 0, 0]);
    w.take_back(&not, 12).await;
    w.settle(12).await;
    assert_eq!(w.playlists().await["on_repeat"].1, four);
}

/// One made in another's place is ordered by sound like any new mix.
#[tokio::test]
async fn a_mix_made_anew_is_ordered_by_the_stored_sounds() {
    let w = heard_together(memory().await).await;
    w.hear_all().await;
    w.only(&[Family::OnRepeat]).await;
    w.build_about(REPEAT, &["T0-0", "T0-1", "T1-0", "T2-0"], 1)
        .await;
    // Two together, as each draws its own seed: about half of the
    // tracks would not sound like the one before by chance.
    let (mut found, mut pairs) = (0, 0);
    for minute in [10, 20] {
        let not = w.say(StatementKind::NotArtist, 0, minute).await;
        assert_eq!(w.build_at(&after(minute).to_rfc3339()).await, [1, 0, 0]);
        let tracks = w.on_repeat().await;
        assert!(tracks.len() >= 20);
        found += breaks(&tracks);
        pairs += tracks.len() - 1;
        w.take_back(&not, minute + 1).await;
        w.build_at(&after(minute + 1).to_rfc3339()).await;
    }
    assert!(found * 3 <= pairs, "{found} of {pairs}");
}

/// Where no other mix can be made, the little that is left stays; with
/// nothing left the playlist goes, and is never emptied.
#[tokio::test]
async fn a_mix_with_nothing_left_goes() {
    let w = heard(memory().await, 2).await;
    w.only(&[Family::OnRepeat]).await;
    w.build_about(REPEAT, &["T0-0", "T1-0", "T0-1"], 1).await;
    w.write_later().await;
    let first = w.say(StatementKind::NotArtist, 0, 10).await;
    assert_eq!(w.settle(10).await, [1, 0, 0]);
    assert_eq!(w.playlists().await["on_repeat"].1, ["T1-0"]);
    assert_eq!(w.settle(11).await, [0, 0, 0]);

    let second = w.say(StatementKind::NotArtist, 1, 12).await;
    assert_eq!(w.settle(12).await, [0, 0, 1]);
    assert_eq!(w.fake.state().playlists.len(), 0);
    let view = w.mix(Family::OnRepeat).await;
    assert!(!view.in_app && view.shortage.is_some());
    assert_eq!(view.state, TargetState::Kept);
    assert_eq!(w.settle(13).await, [0, 0, 0]);

    // Taken back, what there was is there again, though it could not be
    // built today.
    w.take_back(&second, 14).await;
    assert_eq!(w.settle(14).await, [1, 0, 0]);
    assert_eq!(w.playlists().await["on_repeat"].1, ["T1-0"]);
    w.take_back(&first, 15).await;
    assert_eq!(w.settle(15).await, [1, 0, 0]);
    let all = ["T0-0", "T1-0", "T0-1"];
    assert_eq!(w.playlists().await["on_repeat"].1, all);
}

/// A phase changes no playlist; the next edition no longer has the artist,
/// who was in it for nothing but the old plays.
#[tokio::test]
async fn a_phase_counts_from_the_next_edition() {
    let (w, before) = at_home().await;
    let artist = a_guest(&before);
    w.say(StatementKind::Phase, artist, 10).await;
    assert_eq!(w.settle(10).await, [0, 0, 0]);
    assert_eq!(w.playlists().await, before);
    // Monday.
    w.settle(3 * 24 * 60).await;
    for (family, (_, tracks)) in w.playlists().await {
        assert!(!tracks.iter().any(by(artist)), "{family}");
    }
}

/// Each track says whom it is by, and an edition of an earlier release is
/// read all the same.
#[tokio::test]
async fn the_tracks_of_a_mix_say_whom_they_are_by() {
    let (w, before) = at_home().await;
    let edition = w.mix(Family::OnRepeat).await.edition.unwrap();
    let artists = async |edition| {
        let artists = mixes::artists(&w.db, w.service, edition).await.unwrap();
        let mut names: Vec<(i64, Vec<String>)> = artists
            .into_iter()
            .map(|(track, by)| (track, by.into_iter().map(|artist| artist.name).collect()))
            .collect();
        names.sort();
        names
    };
    let stored = artists(&edition).await;
    assert_eq!(stored.len(), before["on_repeat"].1.len());
    let names: HashSet<&String> = stored.iter().flat_map(|(_, names)| names).collect();
    assert!(names.iter().all(|name| name.starts_with("Artist ")));

    let mut old = edition.clone();
    let mut picks: Vec<serde_json::Value> = serde_json::from_str(&old.tracks).unwrap();
    for pick in &mut picks {
        pick.as_object_mut().unwrap().remove("artists").unwrap();
    }
    old.tracks = serde_json::to_string(&picks).unwrap();
    assert_eq!(artists(&old).await, stored);
}

#[tokio::test]
async fn reports_say_nothing_about_statements() {
    let (w, before) = at_home().await;
    w.say(StatementKind::NotArtist, a_guest(&before), 10).await;
    let report = w.try_build(&after(10).to_rfc3339()).await.unwrap();
    let shown = format!("{report:?} {:?}", w.write_later().await);
    assert!(
        !shown.contains("Artist") && !shown.contains("artist"),
        "{shown}"
    );
}

/// What the member says while their mixes are built counts in that run: no
/// other one is queued meanwhile.
#[tokio::test]
async fn a_statement_during_a_build_is_not_missed() {
    let (w, before) = at_home().await;
    let artist = a_guest(&before);
    // Said when the first of the next editions is stored.
    let during = format!(
        r#"CREATE TRIGGER during AFTER INSERT ON mix_edition
           WHEN NOT EXISTS (SELECT 1 FROM mix_statement) BEGIN
               INSERT INTO mix_statement (member_id, kind, artist, artist_name, stated_at)
               VALUES ({}, 'not_artist', '["artist {artist}"]', 'x', '2026-01-01T00:00:00.000Z');
               UPDATE mix_setting SET build_after = '2026-01-01T00:00:00.000Z';
           END"#,
        w.mia
    );
    sqlx::query(sqlx::AssertSqlSafe(during))
        .execute(w.db.pool())
        .await
        .unwrap();
    // Monday: all are renewed.
    w.settle(3 * 24 * 60).await;
    assert_eq!(w.db.mix_statements(w.mia).await.unwrap().len(), 1);
    for (family, (_, tracks)) in w.playlists().await {
        assert!(!tracks.iter().any(by(artist)), "{family}");
    }
    assert!(!w.due(&after(3 * 24 * 60).to_rfc3339()).await);
}

/// A mix made in the place of another and taken back was never shown as far
/// as the next ones are concerned.
#[tokio::test]
async fn a_replacement_taken_back_does_not_count_as_shown() {
    let (w, before) = at_home().await;
    let first = lead(&before);
    let not = w.say(StatementKind::NotArtist, first, 10).await;
    w.settle(10).await;
    let second = lead(&w.playlists().await);
    w.take_back(&not, 11).await;
    w.settle(11).await;
    // The replacement was in the app, so it is still stored.
    assert_eq!(w.editions(Family::AroundArtist).await, 2);
    let account = MixAccount {
        service_id: w.service,
        owner_id: "id-mia".into(),
    };
    let known = mixes::known_mix(&w.db, w.mia, Family::AroundArtist, &account);
    let known = known.await.unwrap().unwrap();
    assert_eq!(known.earlier(), []);
    assert_ne!(first, second);
}

/// A key only a newer release can read keeps no mix from being built.
#[tokio::test]
async fn a_statement_that_cannot_be_read_is_left_out() {
    let (w, before) = at_home().await;
    let odd = r#"{"name":"Artist 1"}"#;
    let kind = StatementKind::NotArtist;
    let said =
        w.db.state_about_artist(w.mia, kind, odd, "Artist 1", after(10));
    said.await.unwrap();
    assert_eq!(w.settle(10).await, [0, 0, 0]);
    assert_eq!(w.playlists().await, before);
}
