//! Playlists in members' accounts, against a local fake that behaves like
//! throwaway Navidromes did (`docs/concept/capabilities.md`).
#![allow(clippy::unwrap_used)]

use starr_adapter_kit::contract::navidrome_playlists::{
    ADMIN_ID, FakePlaylist, Fault, NavidromePlaylistsFake,
};
use starr_adapter_navidrome::{AUTH, DESCRIPTOR, Navidrome};
use starr_core::adapters::{AdapterDescriptor, AdapterError, Budgets, Version};
use starr_core::playlists::{CoverOutcome, PlaylistRef, PlaylistText, Playlists};

const MIA: &str = "id-mia";
const VERSIONS: [&str; 4] = ["0.58.5 (a)", "0.61.0 (b)", "0.64.2 (c)", "0.65.0 (d)"];

async fn fake(version: &str) -> (NavidromePlaylistsFake, Navidrome) {
    let fake = NavidromePlaylistsFake::start(version).await;
    // Tests log in more often than a real server would like.
    let descriptor = AdapterDescriptor {
        budgets: Budgets {
            login_limit: None,
            ..DESCRIPTOR.budgets
        },
        ..DESCRIPTOR
    };
    let navidrome = Navidrome::new(fake.client(&descriptor, AUTH));
    (fake, navidrome)
}

/// With a playlist `p` of three tracks that Mia has from Starr.
async fn with_playlist(version: &str) -> (NavidromePlaylistsFake, Navidrome) {
    let (fake, navidrome) = fake(version).await;
    fake.state().playlists.push(FakePlaylist {
        id: "p".into(),
        owner_id: MIA.into(),
        name: "Mix".into(),
        comment: "Why".into(),
        tracks: ids(&["a", "b", "c"]),
        ..FakePlaylist::default()
    });
    (fake, navidrome)
}

const P: PlaylistRef<'static> = PlaylistRef {
    remote_id: "p",
    owner_id: MIA,
};

fn ids(ids: &[&str]) -> Vec<String> {
    ids.iter().map(|id| (*id).to_owned()).collect()
}

fn text(name: &str) -> PlaylistText {
    PlaylistText {
        name: name.into(),
        description: "Because".into(),
    }
}

fn fault(method: &'static str, path: &'static str, applied: bool) -> Fault {
    Fault {
        method,
        path,
        applied,
        status: 502,
    }
}

#[tokio::test]
async fn a_new_playlist_is_handed_over_complete_and_private() {
    for version in VERSIONS {
        let (fake, navidrome) = fake(version).await;
        let written = navidrome
            .create_playlist(MIA, &text("Mix"), &ids(&["c", "nope", "a", "a"]))
            .await
            .unwrap();
        assert_eq!(written.dropped, ["nope"]);
        let playlist = written.playlist;
        assert_eq!(playlist.owner_id, MIA);
        assert_eq!(playlist.text, text("Mix"));
        assert_eq!(playlist.tracks, ["c", "a", "a"]);
        assert!(!playlist.public);
        let state = fake.state();
        assert_eq!(
            state.writes,
            [
                "POST /api/playlist",
                "POST /api/playlist/made-1/tracks",
                "PUT /api/playlist/made-1"
            ],
            "the tracks are in before the member gets it"
        );
        assert_eq!(state.playlists[0].tracks, ["c", "a", "a"], "{version}");
        assert_eq!(state.logins, 1);
    }
}

#[tokio::test]
async fn a_playlist_is_read_and_found_by_owner_and_name() {
    for version in VERSIONS {
        let (fake, navidrome) = with_playlist(version).await;
        let other = FakePlaylist {
            id: "q".into(),
            owner_id: "id-noah".into(),
            ..fake.state().playlists[0].clone()
        };
        fake.state().playlists.push(other);
        let playlist = navidrome.playlist("p").await.unwrap().unwrap();
        assert_eq!(playlist.tracks, ["a", "b", "c"]);
        assert_eq!(
            navidrome.find_playlists(MIA, "Mix").await.unwrap(),
            [playlist]
        );
        assert_eq!(navidrome.find_playlists(MIA, "mix").await.unwrap(), []);
        assert_eq!(fake.state().writes, ids(&[]), "reads only");
    }
}

#[tokio::test]
async fn gone_is_not_the_same_as_unreachable() {
    for version in VERSIONS {
        let (fake, navidrome) = with_playlist(version).await;
        assert_eq!(navidrome.playlist("gone").await, Ok(None));
        let gone = PlaylistRef {
            remote_id: "gone",
            ..P
        };
        assert!(matches!(
            navidrome.replace_tracks(gone, &ids(&["a"])).await,
            Err(AdapterError::NotFound(_))
        ));
        assert_eq!(navidrome.delete_playlist(gone).await, Ok(()));
        assert_eq!(fake.state().writes, ids(&[]));

        fake.state().faults = vec![fault("GET", "/api/playlist", false)];
        assert!(matches!(
            navidrome.playlist("p").await,
            Err(AdapterError::Transient(_))
        ));
        fake.state().list_incomplete = true;
        assert!(matches!(
            navidrome.playlist("gone").await,
            Err(AdapterError::Unknown(_))
        ));
    }
}

#[tokio::test]
async fn new_tracks_go_in_before_the_old_ones_go_out() {
    for version in VERSIONS {
        let (fake, navidrome) = with_playlist(version).await;
        let written = navidrome
            .replace_tracks(P, &ids(&["d", "nope", "a"]))
            .await
            .unwrap();
        assert_eq!(written.playlist.tracks, ["d", "a"]);
        assert_eq!(written.dropped, ["nope"]);
        let state = fake.state();
        assert_eq!(state.playlists[0].tracks, ["d", "a"], "{version}");
        assert_eq!(
            state.writes,
            [
                "POST /api/playlist/p/tracks",
                "DELETE /api/playlist/p/tracks?id=1&id=2&id=3"
            ]
        );
    }
}

#[tokio::test]
async fn a_playlist_that_has_the_tracks_is_not_written() {
    let (fake, navidrome) = with_playlist(VERSIONS[3]).await;
    let wanted = ids(&["a", "nope", "b", "c"]);
    let written = navidrome.replace_tracks(P, &wanted).await.unwrap();
    assert_eq!(written.dropped, ["nope"]);
    assert_eq!(fake.state().writes, ids(&[]));
}

#[tokio::test]
async fn an_empty_list_is_refused_without_a_request() {
    let (fake, navidrome) = with_playlist(VERSIONS[3]).await;
    let created = navidrome.create_playlist(MIA, &text("Mix"), &[]).await;
    assert!(matches!(created, Err(AdapterError::Rejected(_))));
    let replaced = navidrome.replace_tracks(P, &[]).await;
    assert!(matches!(replaced, Err(AdapterError::Rejected(_))));
    assert_eq!(fake.server.received_requests().await.unwrap().len(), 0);
}

#[tokio::test]
async fn a_list_the_server_takes_nothing_of_changes_nothing() {
    for version in VERSIONS {
        // Unknown to the server from the start, or dropped when written.
        for refused in [ids(&[]), ids(&["d"])] {
            let (fake, navidrome) = with_playlist(version).await;
            let wanted = ids(&[refused.first().map_or("nope", |id| id)]);
            fake.state().refused = refused;
            let replaced = navidrome.replace_tracks(P, &wanted).await;
            assert!(matches!(replaced, Err(AdapterError::Rejected(_))));
            let created = navidrome.create_playlist(MIA, &text("New"), &wanted).await;
            assert!(matches!(created, Err(AdapterError::Rejected(_))));
            let state = fake.state();
            assert_eq!(state.playlists.len(), 1);
            assert_eq!(state.playlists[0].tracks, ["a", "b", "c"]);
        }
    }
}

#[tokio::test]
async fn a_playlist_that_is_public_or_of_somebody_else_is_never_changed() {
    let changes: [fn(&mut FakePlaylist); 3] = [
        |p| p.public = true,
        |p| p.owner_id = "id-noah".into(),
        // The server fills this one by itself.
        |p| p.rules = serde_json::json!({ "all": [] }),
    ];
    for change in changes {
        let (fake, navidrome) = with_playlist(VERSIONS[1]).await;
        change(&mut fake.state().playlists[0]);
        let before = fake.state().playlists.clone();
        let results = [
            navidrome.replace_tracks(P, &ids(&["d"])).await.err(),
            navidrome.describe_playlist(P, &text("New")).await.err(),
            navidrome.set_cover(P, b"image").await.err(),
            navidrome.delete_playlist(P).await.err(),
        ];
        for result in results {
            assert!(
                matches!(result, Some(AdapterError::Rejected(_))),
                "{result:?}"
            );
        }
        assert_eq!(fake.state().playlists, before);
        assert_eq!(fake.state().writes, ids(&[]));
        assert!(navidrome.playlist("p").await.unwrap().is_some());
    }
}

#[tokio::test]
async fn an_expired_session_is_renewed_in_the_middle_of_a_write() {
    for write in 1..=3 {
        let (fake, navidrome) = fake(VERSIONS[3]).await;
        fake.state().expires_at_write = Some(write);
        let written = navidrome
            .create_playlist(MIA, &text("Mix"), &ids(&["a", "b"]))
            .await
            .unwrap();
        assert_eq!(written.playlist.tracks, ["a", "b"]);
        assert_eq!(fake.state().logins, 2);
        assert_eq!(fake.state().playlists.len(), 1);
    }
    for write in 1..=2 {
        let (fake, navidrome) = with_playlist(VERSIONS[3]).await;
        fake.state().expires_at_write = Some(write);
        let written = navidrome.replace_tracks(P, &ids(&["d"])).await.unwrap();
        assert_eq!(written.playlist.tracks, ["d"]);
        assert_eq!(fake.state().logins, 2);
    }
}

#[tokio::test]
async fn a_create_that_fails_halfway_leaves_nothing_behind() {
    for (method, path) in [("POST", "/tracks"), ("GET", "/tracks"), ("PUT", "/made-1")] {
        for applied in [false, true] {
            let (fake, navidrome) = fake(VERSIONS[0]).await;
            fake.state().faults = vec![fault(method, path, applied)];
            let created = navidrome
                .create_playlist(MIA, &text("Mix"), &ids(&["a"]))
                .await;
            // Handed over, only the answer got lost: that is success.
            let done = method == "PUT" && applied;
            assert_eq!(created.is_ok(), done, "{method} {path} {applied}");
            assert_eq!(fake.state().playlists.len(), usize::from(done));
        }
    }
}

#[tokio::test]
async fn what_an_interrupted_create_left_is_removed_by_the_next_one() {
    for lost in [
        // Starr never learned the ID.
        vec![fault("POST", "/api/playlist", true)],
        // The server went away: cleaning up failed too.
        vec![
            fault("POST", "/tracks", false),
            fault("DELETE", "/made-1", false),
        ],
    ] {
        let (fake, navidrome) = fake(VERSIONS[3]).await;
        // The administrator's own ones stay.
        for (id, comment) in [("own", ""), ("own2", "mine")] {
            fake.state().playlists.push(FakePlaylist {
                id: id.into(),
                owner_id: ADMIN_ID.into(),
                name: "Starr (unfinished)".into(),
                comment: comment.into(),
                ..FakePlaylist::default()
            });
        }
        fake.state().faults = lost;
        let wanted = ids(&["a"]);
        let created = navidrome.create_playlist(MIA, &text("Mix"), &wanted).await;
        assert!(matches!(created, Err(AdapterError::Transient(_))));
        assert_eq!(fake.state().playlists.len(), 3);
        assert_eq!(
            navidrome.find_playlists(MIA, "Mix").await.unwrap(),
            [],
            "the member sees nothing of it"
        );
        navidrome
            .create_playlist(MIA, &text("Mix"), &wanted)
            .await
            .unwrap();
        let left: Vec<String> = fake
            .state()
            .playlists
            .iter()
            .map(|p| p.id.clone())
            .collect();
        assert_eq!(left, ["own", "own2", "made-2"]);
    }
}

#[tokio::test]
async fn a_leftover_that_cannot_be_removed_does_not_stop_the_next_create() {
    let (fake, navidrome) = fake(VERSIONS[3]).await;
    let wanted = ids(&["a"]);
    fake.state().faults = vec![
        fault("POST", "/tracks", false),
        fault("DELETE", "/made-1", false),
        fault("DELETE", "/made-1", false),
    ];
    let create = async || navidrome.create_playlist(MIA, &text("Mix"), &wanted).await;
    assert!(create().await.is_err());
    create().await.unwrap();
    assert_eq!(fake.state().playlists.len(), 2);
}

#[tokio::test]
async fn nothing_is_created_for_an_account_that_does_not_exist() {
    let (fake, navidrome) = fake(VERSIONS[3]).await;
    let created = navidrome
        .create_playlist("id-gone", &text("Mix"), &ids(&["a"]))
        .await;
    assert!(matches!(created, Err(AdapterError::NotFound(_))));
    assert_eq!(fake.state().writes, ids(&[]));
}

#[tokio::test]
async fn an_interrupted_replacement_is_never_empty_and_put_right_by_the_next() {
    for version in VERSIONS {
        for (method, applied, left) in [
            ("POST", false, &["a", "b", "c"][..]),
            ("POST", true, &["a", "b", "c", "d", "e"]),
            ("DELETE", false, &["a", "b", "c", "d", "e"]),
        ] {
            let (fake, navidrome) = with_playlist(version).await;
            fake.state().faults = vec![fault(method, "/tracks", applied)];
            let wanted = ids(&["d", "e"]);
            let replaced = navidrome.replace_tracks(P, &wanted).await;
            assert!(matches!(replaced, Err(AdapterError::Transient(_))));
            assert_eq!(fake.state().playlists[0].tracks, left);
            let written = navidrome.replace_tracks(P, &wanted).await.unwrap();
            assert_eq!(written.playlist.tracks, wanted);
            assert_eq!(fake.state().playlists[0].tracks, wanted);
        }
    }
}

#[tokio::test]
async fn tracks_the_member_could_not_play_count_as_dropped() {
    let (fake, navidrome) = with_playlist(VERSIONS[3]).await;
    fake.state().missing = ids(&["d"]);
    fake.state().elsewhere = ids(&["e"]);
    let silent = ids(&["d", "e"]);
    for result in [
        navidrome.replace_tracks(P, &silent).await,
        navidrome.create_playlist(MIA, &text("New"), &silent).await,
    ] {
        assert!(matches!(result, Err(AdapterError::Rejected(_))));
    }
    assert_eq!(fake.state().writes, ids(&[]));
    let wanted = ids(&["d", "f", "e"]);
    let written = navidrome.replace_tracks(P, &wanted).await.unwrap();
    assert_eq!(written.playlist.tracks, ["f"]);
    assert_eq!(written.dropped, silent);
    // An administrator sees every library.
    let written = navidrome
        .create_playlist(ADMIN_ID, &text("New"), &wanted)
        .await
        .unwrap();
    assert_eq!(written.dropped, ["d"]);
}

#[tokio::test]
async fn two_replacements_at_once_do_not_empty_the_playlist() {
    let (fake, navidrome) = with_playlist(VERSIONS[3]).await;
    let (d, e) = (ids(&["d"]), ids(&["e"]));
    let (one, two) = tokio::join!(
        navidrome.replace_tracks(P, &d),
        navidrome.replace_tracks(P, &e)
    );
    assert_eq!(one.unwrap().playlist.tracks, ["d"]);
    assert_eq!(two.unwrap().playlist.tracks, ["e"]);
    // Whichever came last.
    let left = fake.state().playlists[0].tracks.clone();
    assert!(left == d || left == e, "{left:?}");
}

#[tokio::test]
async fn a_long_playlist_is_replaced_as_a_whole() {
    let (fake, navidrome) = with_playlist(VERSIONS[3]).await;
    let long: Vec<String> = ["a", "b", "c"]
        .repeat(84)
        .iter()
        .map(|s| (*s).into())
        .collect();
    let written = navidrome.replace_tracks(P, &long).await.unwrap();
    assert_eq!(written.playlist.tracks, long);
    let written = navidrome.replace_tracks(P, &ids(&["d"])).await.unwrap();
    assert_eq!(written.playlist.tracks, ["d"]);
    // All old ones go at once, so that no part of them can stay.
    assert_eq!(fake.state().writes.len(), 4);
}

#[tokio::test]
async fn a_busy_server_is_not_taken_for_a_refusal() {
    // Navidrome answers 400 to whatever goes wrong while it adds tracks.
    let (fake, navidrome) = with_playlist(VERSIONS[3]).await;
    fake.state().faults = vec![Fault {
        status: 400,
        ..fault("POST", "/tracks", true)
    }];
    let replaced = navidrome.replace_tracks(P, &ids(&["d"])).await;
    assert!(matches!(replaced, Err(AdapterError::Transient(_))));
}

#[tokio::test]
async fn a_member_who_edits_during_a_replacement_loses_nothing() {
    let (fake, navidrome) = with_playlist(VERSIONS[3]).await;
    let wanted = ids(&["d"]);
    // The old tracks are not where they were: none is removed.
    fake.state().member_edits = Some((2, ids(&["a", "c", "d"])));
    let replaced = navidrome.replace_tracks(P, &wanted).await;
    assert!(matches!(replaced, Err(AdapterError::Unknown(_))));
    assert_eq!(fake.state().playlists[0].tracks, ["a", "c", "d"]);
    // One added at the end stays.
    fake.state().member_edits = Some((2, ids(&["a", "c", "d", "d", "f"])));
    let written = navidrome.replace_tracks(P, &wanted).await.unwrap();
    assert_eq!(written.playlist.tracks, ["d", "f"]);
    // So does one added just before the new ones.
    fake.state().member_edits = Some((2, ids(&["d", "f", "a", "e"])));
    let wanted = ids(&["e"]);
    let written = navidrome.replace_tracks(P, &wanted).await.unwrap();
    assert_eq!(written.playlist.tracks, ["a", "e"]);
    assert_eq!(written.dropped, ids(&[]));
}

#[tokio::test]
async fn name_and_description_change_without_the_tracks() {
    for version in VERSIONS {
        let (fake, navidrome) = with_playlist(version).await;
        let playlist = navidrome.describe_playlist(P, &text("New")).await.unwrap();
        assert_eq!(playlist.text, text("New"));
        assert_eq!(playlist.tracks, ["a", "b", "c"]);
        assert_eq!(fake.state().playlists[0].owner_id, MIA);
    }
}

#[tokio::test]
async fn a_cover_is_uploaded_where_the_server_takes_one() {
    for version in &VERSIONS[1..] {
        let (fake, navidrome) = with_playlist(version).await;
        let image = b"\x89PNG\r\n\x1a\n\0\xff";
        assert_eq!(navidrome.set_cover(P, image).await, Ok(CoverOutcome::Set));
        let form = fake.state().playlists[0].cover.clone();
        assert!(form.windows(image.len()).any(|w| w == image));
        let head = String::from_utf8_lossy(&form);
        assert!(head.contains("name=\"image\"; filename=\"image\"\r\n"));
    }
    let (fake, navidrome) = with_playlist("0.60.3 (x)").await;
    assert_eq!(
        navidrome.set_cover(P, b"image").await,
        Ok(CoverOutcome::Unsupported)
    );
    assert_eq!(fake.state().writes, ids(&[]));
}

#[tokio::test]
async fn a_playlist_is_deleted() {
    for version in VERSIONS {
        let (fake, navidrome) = with_playlist(version).await;
        fake.state().faults = vec![fault("DELETE", "/p", false)];
        assert!(navidrome.delete_playlist(P).await.is_err());
        navidrome.delete_playlist(P).await.unwrap();
        assert_eq!(fake.state().playlists, []);
    }
}

#[tokio::test]
async fn an_old_server_gets_no_writes() {
    let (fake, navidrome) = with_playlist("0.57.0 (x)").await;
    let old = AdapterError::VersionUnsupported {
        found: Version::new(0, 57, 0, 0),
        min: Version::new(0, 58, 0, 0),
    };
    let one = ids(&["d"]);
    let results = [
        navidrome
            .create_playlist(MIA, &text("New"), &one)
            .await
            .err(),
        navidrome.replace_tracks(P, &one).await.err(),
        navidrome.describe_playlist(P, &text("New")).await.err(),
        navidrome.set_cover(P, b"image").await.err(),
        navidrome.delete_playlist(P).await.err(),
    ];
    for result in results {
        assert_eq!(result, Some(old.clone()));
    }
    assert_eq!(fake.state().writes, ids(&[]));
}
