//! Reading an account's play history, against a local fake seeded with
//! answers recorded from a throwaway Navidrome 0.65.0.
#![allow(clippy::unwrap_used)]

use std::collections::HashMap;

use secrecy::SecretString;
use starr_adapter_kit::contract::navidrome_plays::NavidromePlaysFake;
use starr_adapter_kit::{Endpoint, LoginCredential, ServiceClient};
use starr_adapter_navidrome::{AUTH, DESCRIPTOR, NavidromePlays};
use starr_core::adapters::{AdapterError, Version};
use starr_core::plays::{PlayHistory, RecordedPlay, Song};
use url::Url;

const RECORDED: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/fixtures/0.65.0/recorded");

async fn fake() -> (NavidromePlaysFake, NavidromePlays) {
    let fake = NavidromePlaysFake::start(RECORDED).await;
    let endpoint = Endpoint {
        base_url: Url::parse(&fake.server.uri()).unwrap(),
        auth: AUTH,
        credential: LoginCredential::encode("", &SecretString::from(String::new())),
    };
    let client = ServiceClient::new(&DESCRIPTOR, endpoint).unwrap();
    (fake, NavidromePlays::new(client))
}

async fn log_in(plays: &mut NavidromePlays, password: &str) -> Result<(), AdapterError> {
    plays
        .log_in("mia", &SecretString::from(password.to_owned()))
        .await
}

/// Everything, newest first, and the number of pages.
async fn read(plays: &mut NavidromePlays) -> Result<(Vec<RecordedPlay>, usize), AdapterError> {
    let (mut all, mut pages, mut before) = (Vec::new(), 0, None);
    loop {
        let page = plays.plays(before).await?;
        all.extend(page.plays);
        pages += 1;
        before = page.next;
        if before.is_none() {
            return Ok((all, pages));
        }
    }
}

#[tokio::test]
async fn an_account_reads_its_own_plays_the_last_one_first() {
    let (_fake, mut plays) = fake().await;
    log_in(&mut plays, "throwaway-1").await.unwrap();
    let page = plays.plays(None).await.unwrap();
    assert_eq!((page.total, page.next), (10, None));
    let times: Vec<i64> = page.plays.iter().map(|p| p.played_at).collect();
    let expected: Vec<i64> = (1..=10).rev().map(|i| 1_790_000_000 + i * 100).collect();
    assert_eq!(times, expected);

    let password = SecretString::from("throwaway-1".to_owned());
    plays.log_in("noah", &password).await.unwrap();
    let page = plays.plays(None).await.unwrap();
    assert_eq!((page.total, page.plays.len(), page.next), (0, 0, None));
}

#[tokio::test]
async fn songs_are_described_as_in_plays_sent_live() {
    let (fake, mut plays) = fake().await;
    log_in(&mut plays, "throwaway-1").await.unwrap();
    let id = |title: &str| fake.song(title);
    let ids = [
        id("Blank One"),
        id("Blank Two"),
        id("bare"),
        id("  Spaced  Title "),
        "purged".to_owned(),
    ];
    let songs: HashMap<String, Song> = plays.songs(&ids).await.unwrap();
    assert_eq!(songs.len(), 4, "a song the server does not know is missing");
    let some = |s: &str| Some(s.to_owned());
    let mbid = |n: u32| Some(format!("00000000-0000-4000-8000-{n:012}"));
    assert_eq!(
        songs[&ids[0]],
        Song {
            artist: "The Placeholders".into(),
            title: "Blank One".into(),
            album: some("Lorem"),
            track_number: Some(1),
            duration_ms: Some(40_500),
            recording_mbid: mbid(11),
            release_mbid: mbid(21),
            release_group_mbid: mbid(31),
            artist_names: vec![some("The Placeholders")],
            artist_mbids: vec![mbid(1)],
        }
    );
    let two = &songs[&ids[1]];
    assert_eq!(two.artist, "The Placeholders feat. Sample Trio");
    // 41.23 in 32 bits times 1000, cut off.
    assert_eq!(two.duration_ms, Some(41_230));
    assert_eq!(two.recording_mbid, None);
    assert_eq!(
        two.artist_names,
        [some("The Placeholders"), some("Sample Trio")]
    );
    assert_eq!(two.artist_mbids, [mbid(1), mbid(2)]);
    let bare = &songs[&ids[2]];
    assert_eq!(
        (bare.track_number, &bare.artist_mbids[..]),
        (None, &[None][..])
    );
    assert_eq!(songs[&ids[3]].title, "Spaced  Title");

    // Many at once, and no artist twice.
    let artists = fake.asked("/api/artist").await;
    let mut many: Vec<String> = (0..250).map(|i| format!("unknown{i}")).collect();
    many.push(id("Blank Three"));
    let before = fake.asked("/api/song").await;
    assert_eq!(plays.songs(&many).await.unwrap().len(), 1);
    assert_eq!(fake.asked("/api/song").await - before, 3);
    assert_eq!(fake.asked("/api/artist").await, artists);
}

#[tokio::test]
async fn a_long_history_is_read_whole_while_plays_are_added() {
    let (fake, mut plays) = fake().await;
    let song = fake.song("Blank One");
    for at in 0..2_490 {
        fake.state().account("mia").play(&song, 1_800_000_000 + at);
    }
    log_in(&mut plays, "throwaway-1").await.unwrap();
    let first = plays.plays(None).await.unwrap();
    assert_eq!((first.total, first.plays.len()), (2_500, 1_000));
    fake.state().account("mia").play(&song, 1_900_000_000);
    let second = plays.plays(first.next).await.unwrap();
    let third = plays.plays(second.next).await.unwrap();
    assert_eq!(third.next, None);
    let mut times: Vec<i64> = [first.plays, second.plays, third.plays]
        .concat()
        .iter()
        .map(|p| p.played_at)
        .collect();
    assert_eq!(times.len(), 2_500);
    assert_eq!(
        times.first(),
        Some(&1_800_002_489),
        "the late one is not part"
    );
    times.dedup();
    assert_eq!(times.len(), 2_500);
}

#[tokio::test]
async fn a_history_that_lost_plays_meanwhile_is_not_taken_for_complete() {
    let (fake, mut plays) = fake().await;
    let song = fake.song("Blank One");
    for at in 0..1_500 {
        fake.state().account("mia").play(&song, 1_800_000_000 + at);
    }
    log_in(&mut plays, "throwaway-1").await.unwrap();
    // After the count and the first page.
    fake.state().purge_after = Some((1, fake.song("bare")));
    assert!(matches!(
        read(&mut plays).await,
        Err(AdapterError::Unknown(_))
    ));
    let (all, pages) = read(&mut plays).await.unwrap();
    assert_eq!((all.len(), pages), (1_508, 2));
}

#[tokio::test]
async fn a_refused_login_a_locked_one_and_an_old_server_are_told_apart() {
    let (fake, mut plays) = fake().await;
    assert_eq!(
        log_in(&mut plays, "wrong").await,
        Err(AdapterError::CredentialsInvalid)
    );
    fake.state().version = "0.63.2 (be10f89c)".into();
    assert_eq!(
        log_in(&mut plays, "throwaway-1").await,
        Err(AdapterError::VersionUnsupported {
            found: Version::new(0, 63, 2, 0),
            min: Version::new(0, 64, 0, 0),
        })
    );
    assert_eq!(fake.state().logins, 1, "an old server gets no password");
    fake.state().version = "0.64.0 (1072e9f7)".into();
    log_in(&mut plays, "throwaway-1").await.unwrap();
    fake.state().logins_locked = true;
    assert!(matches!(
        log_in(&mut plays, "throwaway-1").await,
        Err(AdapterError::Throttled { .. })
    ));
    let (fake, mut plays) = self::fake().await;
    fake.state().down = true;
    assert!(matches!(
        log_in(&mut plays, "throwaway-1").await,
        Err(AdapterError::Transient(_))
    ));
}
