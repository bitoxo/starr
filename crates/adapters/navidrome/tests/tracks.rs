//! Listing all tracks, against a local fake seeded with answers recorded
//! from a throwaway Navidrome 0.65.0.
#![allow(clippy::unwrap_used)]

use secrecy::SecretString;
use serde_json::{Value, json};
use starr_adapter_kit::contract::navidrome_plays::NavidromePlaysFake;
use starr_adapter_kit::{Endpoint, LoginCredential, ServiceClient};
use starr_adapter_navidrome::{AUTH, DESCRIPTOR, Navidrome};
use starr_core::adapters::{AdapterError, Version};
use starr_core::plays::Song;
use starr_core::tracks::{Track, TrackInventory};
use url::Url;

const RECORDED: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/fixtures/0.65.0/recorded");

fn recorded() -> Vec<Value> {
    let text = std::fs::read_to_string(format!("{RECORDED}/song_list.json")).unwrap();
    serde_json::from_str(&text).unwrap()
}

async fn fake(songs: Vec<Value>) -> (NavidromePlaysFake, Navidrome) {
    let fake = NavidromePlaysFake::start(RECORDED).await;
    fake.state().admins = vec!["mia".into()];
    fake.state().songs = songs;
    let endpoint = Endpoint {
        base_url: Url::parse(&fake.server.uri()).unwrap(),
        auth: AUTH,
        credential: LoginCredential::encode("mia", &SecretString::from("throwaway-1".to_owned())),
    };
    let client = ServiceClient::new(&DESCRIPTOR, endpoint).unwrap();
    (fake, Navidrome::new(client))
}

#[tokio::test]
async fn tracks_come_with_everything_that_describes_them() {
    let (fake, navidrome) = fake(recorded()).await;
    let page = navidrome.tracks(0).await.unwrap();
    assert_eq!((page.total, page.next), (Some(6), None));
    assert_eq!(page.listed.len(), 6);
    let paths: Vec<&str> = page.tracks.iter().map(|t| &*t.path).collect();
    assert_eq!(
        paths,
        [
            "Lorem/1-01.flac",
            "Lorem/2-01.flac",
            "loose/bare.flac",
            "Lorem/1-02.flac",
            "Mix/01.flac"
        ],
        "the one without its file is listed, but no track"
    );
    let some = |s: &str| Some(s.to_owned());
    let mbid = |n: u32| Some(format!("00000000-0000-4000-8000-{n:012}"));
    let one = &page.tracks[0];
    assert!(page.listed.contains(&one.remote_id));
    assert_eq!(
        *one,
        Track {
            remote_id: one.remote_id.clone(),
            library_id: "1".into(),
            path: "Lorem/1-01.flac".into(),
            song: Song {
                artist: "The Placeholders".into(),
                title: "Blank One".into(),
                album: some("Lorem"),
                track_number: Some(1),
                duration_ms: Some(41_230),
                recording_mbid: mbid(11),
                release_mbid: mbid(21),
                release_group_mbid: mbid(31),
                artist_names: vec![some("The Placeholders")],
                artist_mbids: Vec::new(),
            },
            disc_number: Some(1),
            album_artist: some("The Placeholders"),
            year: Some(2019),
            genres: vec!["Ambient".into(), "Drone".into()],
            compilation: false,
            file: some("638372 2026-12-20T01:14:37.829306538Z"),
        }
    );
    let bare = &page.tracks[2];
    assert_eq!((bare.disc_number, bare.year), (None, None));
    assert_eq!((bare.song.track_number, bare.genres.len()), (None, 0));
    let guests = &page.tracks[3].song.artist_names;
    assert_eq!(*guests, [some("The Placeholders"), some("Sample Trio")]);
    assert!(page.tracks[4].compilation);
    assert_eq!(fake.state().logins, 1);
}

#[tokio::test]
async fn a_large_library_is_read_in_pages_with_one_login() {
    let song = recorded().remove(1);
    let songs = (0..1_200)
        .map(|i| {
            let mut song = song.clone();
            song["id"] = json!(format!("{i:05}"));
            song
        })
        .collect();
    let (fake, navidrome) = fake(songs).await;
    let (mut listed, mut pages, mut from) = (Vec::new(), Vec::new(), Some(0));
    while let Some(start) = from {
        let page = navidrome.tracks(start).await.unwrap();
        assert_eq!(page.total, Some(1_200));
        pages.push(page.tracks.len());
        listed.extend(page.listed);
        from = page.next;
    }
    assert_eq!(pages, [500, 500, 200]);
    listed.dedup();
    assert_eq!(listed.len(), 1_200);
    assert_eq!(fake.state().logins, 1);
    assert_eq!(fake.asked("/rest/ping").await, 1);
}

#[tokio::test]
async fn an_empty_library_and_one_without_a_total_end_at_once() {
    let (fake, navidrome) = fake(Vec::new()).await;
    let page = navidrome.tracks(0).await.unwrap();
    assert_eq!(
        (page.listed.len(), page.total, page.next),
        (0, Some(0), None)
    );
    fake.state().songs = recorded();
    fake.state().no_track_total = true;
    let page = navidrome.tracks(0).await.unwrap();
    assert_eq!((page.listed.len(), page.total, page.next), (6, None, None));
}

#[tokio::test]
async fn an_old_server_is_refused_before_the_login() {
    let (fake, navidrome) = fake(recorded()).await;
    fake.state().version = "0.57.0 (abc)".into();
    assert_eq!(
        navidrome.tracks(0).await,
        Err(AdapterError::VersionUnsupported {
            found: Version::new(0, 57, 0, 0),
            min: Version::new(0, 58, 0, 0),
        })
    );
    assert_eq!(fake.state().logins, 0);
}

#[tokio::test]
async fn an_unexpected_answer_is_not_quoted() {
    let mut songs = recorded();
    for song in &mut songs {
        song["title"] = json!(["Blank One"]);
    }
    let (_fake, navidrome) = fake(songs).await;
    let err = navidrome.tracks(0).await.unwrap_err();
    assert_eq!(
        err,
        AdapterError::Unknown("response of GET api/song is not the expected JSON".into())
    );
}
