use starr_core::adapters::SecretClass;

use super::*;
use crate::plays::tests::{MIA_TOKEN, NOAH_TOKEN, plan, play, song, world};
use crate::services::{NewServiceInstance, StoredCredential};
use crate::test_support::t0;

pub(crate) async fn service(db: &Database, name: &str) -> i64 {
    let credential = StoredCredential {
        ciphertext: b"sealed".to_vec(),
        recipient: "age1test".to_owned(),
        class: SecretClass::ServiceCredential,
    };
    let new = NewServiceInstance {
        adapter_type: "navidrome",
        name,
        base_url: &format!("http://{name}:4533"),
        public_url: None,
        credential: &credential,
    };
    db.create_service(&new, t0()).await.unwrap().id
}

fn track(remote_id: &str, title: &str) -> Track {
    Track {
        remote_id: remote_id.into(),
        library_id: "1".into(),
        path: format!("{title}.flac"),
        song: Song {
            artist_names: vec![Some("The Placeholders".into()), None],
            duration_ms: Some(1_000),
            ..song(title)
        },
        disc_number: Some(2),
        album_artist: Some("Various Artists".into()),
        year: Some(2020),
        genres: vec!["Ambient".into()],
        compilation: true,
        file: Some("484149 2026-12-20".into()),
    }
}

async fn store(db: &Database, service: i64, tracks: &[Track]) {
    let writes: Vec<_> = tracks
        .iter()
        .map(|track| TrackWrite { id: None, track })
        .collect();
    assert!(db.store_tracks(service, &writes).await.unwrap());
}

async fn count(db: &Database, sql: &'static str) -> i64 {
    let (n,): (i64,) = sqlx::query_as(sql).fetch_one(db.pool()).await.unwrap();
    n
}

/// Every song is the first track of the service.
async fn match_all_to_first(db: &Database, service: i64) {
    let first = db.track_ids(service).await.unwrap()[0].0;
    let find = |_: &Song| {
        Some(Match {
            track: first,
            method: Method::Names,
        })
    };
    db.match_songs(service, Songs::All, 0, 100, find)
        .await
        .unwrap();
}

#[tokio::test]
async fn a_track_is_read_as_it_was_written_and_keeps_its_row_under_a_new_id() {
    let (db, ..) = world().await;
    let nd = service(&db, "nd").await;
    let one = track("a", "One");
    store(&db, nd, std::slice::from_ref(&one)).await;
    let ids = ["a".to_owned(), "b".to_owned()];
    let stored = db.tracks_by_remote_id(nd, &ids).await.unwrap();
    assert_eq!(stored.len(), 1);
    let id = stored["a"].id;
    assert_eq!(stored["a"].track, one);

    let absence = Absence {
        missing_runs: 2,
        missing_since: Some(t0()),
        gone_since: Some(t0()),
    };
    db.store_track_absences(nd, &[(id, absence)]).await.unwrap();
    assert_eq!(db.tracks_by_id(&[id]).await.unwrap()[0].absence, absence);
    assert_eq!(db.present_tracks(nd, 0, 9).await.unwrap(), []);

    let mut bare = track("b", "One");
    bare.genres = Vec::new();
    bare.song.artist_names = Vec::new();
    bare.year = None;
    let write = TrackWrite {
        id: Some(id),
        track: &bare,
    };
    assert!(db.store_tracks(nd, &[write]).await.unwrap());
    let present = db.present_tracks(nd, 0, 9).await.unwrap();
    assert_eq!(present[0].track, bare);
    assert_eq!(
        (present[0].id, present[0].absence),
        (id, Absence::default())
    );
}

#[tokio::test]
async fn a_change_of_the_tracks_asks_for_matching_again() {
    let (db, ..) = world().await;
    let nd = service(&db, "nd").await;
    let matched = async || db.track_listing(nd).await.unwrap().matched;
    assert_eq!(db.track_listing(nd).await.unwrap(), TrackListing::default());
    store(&db, nd, &[track("a", "One")]).await;
    assert!(!matched().await);
    db.finish_matching(nd).await.unwrap();
    assert!(db.finish_track_listing(nd, t0(), true).await.unwrap());
    let listing = db.track_listing(nd).await.unwrap();
    assert_eq!((listing.listed_at, listing.matched), (Some(t0()), true));

    let id = db.track_ids(nd).await.unwrap()[0].0;
    let mut absence = Absence {
        missing_runs: 1,
        missing_since: Some(t0()),
        gone_since: None,
    };
    db.store_track_absences(nd, &[(id, absence)]).await.unwrap();
    assert!(
        matched().await,
        "a track that is only missing stays matched"
    );
    absence.gone_since = Some(t0());
    db.store_track_absences(nd, &[(id, absence)]).await.unwrap();
    assert!(!matched().await);
}

#[tokio::test]
async fn songs_are_matched_in_batches_and_new_ones_alone() {
    let (db, ..) = world().await;
    let nd = service(&db, "nd").await;
    store(&db, nd, &[track("a", "One")]).await;
    let one = db.track_ids(nd).await.unwrap()[0].0;
    let plays = [
        play(0, song("One")),
        play(1, song("One")),
        play(2, song("Two")),
        play(3, song("Three")),
    ];
    db.record_plays(&MIA_TOKEN, &plays).await.unwrap();
    db.record_plays(&NOAH_TOKEN, &plays[..1]).await.unwrap();
    let find = |song: &Song| {
        (song.title == "One").then_some(Match {
            track: one,
            method: Method::Recording,
        })
    };
    assert!(db.has_unmatched_songs(nd).await.unwrap());
    let last = db.match_songs(nd, Songs::New, 0, 2, find).await.unwrap();
    let last = db
        .match_songs(nd, Songs::New, last.unwrap(), 2, find)
        .await
        .unwrap();
    let end = db.match_songs(nd, Songs::New, last.unwrap(), 2, find).await;
    assert_eq!(end.unwrap(), None);
    assert!(!db.has_unmatched_songs(nd).await.unwrap());
    let totals = db.match_totals(nd).await.unwrap();
    assert_eq!(totals.matched[0], MatchCount { songs: 1, plays: 3 });
    assert_eq!(totals.unmatched, MatchCount { songs: 2, plays: 2 });

    // Looked at once; again only when asked for all.
    let nothing = |_: &Song| None;
    assert_eq!(
        db.match_songs(nd, Songs::New, 0, 9, nothing).await.unwrap(),
        None
    );
    db.match_songs(nd, Songs::All, 0, 9, nothing).await.unwrap();
    assert_eq!(db.match_totals(nd).await.unwrap().unmatched.songs, 3);
}

#[tokio::test]
async fn deleting_a_service_takes_its_tracks_and_matches_and_no_others() {
    let (db, ..) = world().await;
    let (nd, other) = (service(&db, "nd").await, service(&db, "other").await);
    db.record_plays(&MIA_TOKEN, &[play(0, song("One"))])
        .await
        .unwrap();
    for service in [nd, other] {
        store(&db, service, &[track("a", "One")]).await;
        match_all_to_first(&db, service).await;
    }
    assert!(db.delete_service(nd, t0()).await.unwrap());
    for table in [
        "SELECT COUNT(*) FROM track",
        "SELECT COUNT(*) FROM track_listing",
        "SELECT COUNT(*) FROM song_track",
        "SELECT COUNT(*) FROM song",
    ] {
        assert_eq!(count(&db, table).await, 1, "{table}");
    }
    // A run that was under way writes nothing more.
    let one = track("b", "Two");
    let write = TrackWrite {
        id: None,
        track: &one,
    };
    assert!(!db.store_tracks(nd, &[write]).await.unwrap());
    assert!(!db.finish_track_listing(nd, t0(), true).await.unwrap());
    let after = db.match_songs(nd, Songs::All, 0, 9, |_| None).await;
    assert_eq!(after.unwrap(), None);
}

#[tokio::test]
async fn the_matches_of_a_members_songs_go_with_their_plays() {
    let (db, mia, noah) = world().await;
    let nd = service(&db, "nd").await;
    store(&db, nd, &[track("a", "One")]).await;
    let plays = [play(0, song("Shared")), play(1, song("Only Mia"))];
    db.record_plays(&MIA_TOKEN, &plays).await.unwrap();
    db.record_plays(&NOAH_TOKEN, &plays[..1]).await.unwrap();
    match_all_to_first(&db, nd).await;
    assert_eq!(count(&db, "SELECT COUNT(*) FROM song_track").await, 2);
    db.delete_plays(mia).await.unwrap();
    assert_eq!(count(&db, "SELECT COUNT(*) FROM song_track").await, 1);
    db.delete_plays(noah).await.unwrap();
    assert_eq!(count(&db, "SELECT COUNT(*) FROM song_track").await, 0);
    assert_eq!(count(&db, "SELECT COUNT(*) FROM track").await, 1);
}

#[tokio::test]
async fn large_tables_are_searched_not_scanned() {
    let (db, ..) = world().await;
    for (sql, search) in [
        (
            SONGS.replace("(?3 OR m.song_id IS NULL)", "m.song_id IS NULL"),
            "SEARCH s USING INTEGER PRIMARY KEY (rowid>?)",
        ),
        (
            MATCH_TOTALS.to_owned(),
            "SEARCH play USING COVERING INDEX play_song (song_id=?)",
        ),
    ] {
        let plan = plan(&db, &sql).await;
        assert!(plan.contains(search), "{plan}");
    }
}
