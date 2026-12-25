use super::*;
use crate::mixes::tests::{at, mixes};

fn new(account: &MixAccount, minute: i64) -> NewKept<'_> {
    NewKept {
        family: "on_repeat",
        account,
        built_at: at(minute),
        name: "Title",
        language: "en",
        seed: u64::MAX,
        about: "{}",
        tracks: &[3, 1, 2],
    }
}

#[tokio::test]
async fn an_edition_is_there_once_for_a_member_and_an_account() {
    let w = mixes().await;
    let keep = |member, minute| w.db.keep_mix(member, new(&w.account, minute), at(5));
    assert!(keep(w.mia, 1).await.unwrap());
    assert!(!keep(w.mia, 1).await.unwrap());
    assert!(keep(w.mia, 2).await.unwrap());
    assert!(keep(w.noah, 1).await.unwrap());
    assert_eq!(w.db.kept_mixes(w.mia).await.unwrap().len(), 2);

    let kept = w.db.claim_kept_mix(&[], at(5)).await.unwrap().unwrap();
    assert_eq!((kept.seed, kept.tracks), (u64::MAX, vec![3, 1, 2]));
}

#[tokio::test]
async fn only_the_run_that_holds_it_writes_it_down() {
    let w = mixes().await;
    w.db.keep_mix(w.mia, new(&w.account, 1), at(5))
        .await
        .unwrap();
    let claim = |minute| w.db.claim_kept_mix(&[], at(minute));
    assert!(w.db.claim_kept_mix(&[w.nd], at(5)).await.unwrap().is_none());
    let first = claim(5).await.unwrap().unwrap();
    assert!(claim(5).await.unwrap().is_none());
    assert!(w.db.save_kept_mix(&first).await.unwrap());
    // Ten minutes later it counts as interrupted.
    let mut second = claim(16).await.unwrap().unwrap();
    assert!(!w.db.save_kept_mix(&first).await.unwrap());
    second.state = KeptState::Kept;
    second.playlist_id = Some("p".into());
    assert!(w.db.finish_kept_mix(&second, None).await.unwrap());
    assert!(claim(60 * 24 * 365).await.unwrap().is_none());
    let playlists = |except| w.db.kept_playlists(w.nd, except);
    assert_eq!(playlists(None).await.unwrap(), ["p"]);
    assert_eq!(playlists(Some(second.id)).await.unwrap(), [""; 0]);
    // The tracks are on the server now.
    let (tracks,): (String,) = sqlx::query_as("SELECT tracks FROM kept_mix")
        .fetch_one(&w.db.pool)
        .await
        .unwrap();
    assert_eq!(tracks, "[]");
}
