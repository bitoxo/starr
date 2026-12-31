//! The wishlist as the source of music: albums stand on it until the music
//! server has them. It has a real server behind its address here, which
//! must never hear from Starr.

use chrono::TimeDelta;
use starr_core::notifications::NotificationKind;
use starr_db::requests::AcquisitionRecord;

use super::*;

const OK_COMPUTER: &str = "b1392450-e666-3926-a536-22c65f834433";
const KID_A: &str = "0bad0000-0000-4000-8000-00000000000a";

struct Wishlist {
    env: Env,
    id: i64,
    navidrome: i64,
    /// Listens at the address of the wishlist's row.
    server: MockServer,
}

/// A music server (never asked: `requests.*` read its inventory) and the
/// wishlist as the source of music.
async fn wishlist() -> Wishlist {
    let env = env().await;
    let server = MockServer::start().await;
    let navidrome = env.instance("navidrome", &server.uri()).await;
    sqlx::query(
        "INSERT INTO service_role (category, kind, service_instance_id, created_at, updated_at)
         VALUES ('music', 'consume', ?1, ?2, ?2)",
    )
    .bind(navidrome)
    .bind("2026-01-01T00:00:00.000Z")
    .execute(env.db.pool())
    .await
    .unwrap();
    let role = env.db.choose_wishlist(Utc::now()).await.unwrap();
    let id = role.service_instance_id;
    sqlx::query("UPDATE service_instance SET base_url = ? WHERE id = ?")
        .bind(server.uri())
        .bind(id)
        .execute(env.db.pool())
        .await
        .unwrap();
    Wishlist {
        env,
        id,
        navidrome,
        server,
    }
}

impl Wishlist {
    async fn tracks(&self, count: u32) {
        sqlx::query(
            "UPDATE catalog_item SET metadata = json_object('trackCount', ?),
                 metadata_source = 'musicbrainz', metadata_fetched_at = '2026-01-01T00:00:00.000Z',
                 metadata_expires_at = '2026-01-02T00:00:00.000Z' WHERE kind = 'album'",
        )
        .bind(count)
        .execute(self.env.db.pool())
        .await
        .unwrap();
    }

    /// The music server lists album `rg` with `tracks`.
    async fn arrives(&self, rg: &str, tracks: u32) {
        sqlx::query(
            "INSERT INTO inventory (service_instance_id, natural_key, kind, remote_id, title,
                 present_since, last_seen, tracks)
             VALUES (?1, ?2, 'album', ?3, 'Album', ?4, ?4, ?5)
             ON CONFLICT (service_instance_id, natural_key) DO UPDATE SET tracks = excluded.tracks",
        )
        .bind(self.navidrome)
        .bind(format!("album:mbrg:{rg}"))
        .bind(rg)
        .bind("2026-01-02T00:00:00.000Z")
        .bind(tracks)
        .execute(self.env.db.pool())
        .await
        .unwrap();
    }

    async fn sync(&self) -> Report {
        self.env
            .jobs
            .run(JobKind::AcquisitionsSync, self.env.ctx())
            .await
            .unwrap()
    }

    async fn album(&self, rg: &str) -> AcquisitionRecord {
        self.env.album(rg).await
    }

    /// `MusicBrainz` answers: "OK Computer" has 12 tracks.
    async fn musicbrainz(mut self) -> (Self, MockServer) {
        let mb = MockServer::start().await;
        let release = "0bad0000-0000-4000-8000-0000000000f1";
        Mock::given(wiremock::matchers::path(format!(
            "/ws/2/release-group/{OK_COMPUTER}"
        )))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "id": OK_COMPUTER, "title": "OK Computer", "primary-type": "Album",
            "artist-credit": [], "releases": [{ "id": release, "title": "OK Computer",
                "status": "Official", "date": "1997-05-21" }],
        })))
        .mount(&mb)
        .await;
        Mock::given(wiremock::matchers::path(format!("/ws/2/release/{release}")))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "id": release, "title": "OK Computer", "media": [{ "track-count": 12 }],
            })))
            .mount(&mb)
            .await;
        let access = Arc::new(crate::catalog::CatalogAccess::new(
            starr_secrets::CatalogTokenKey::generate(),
        ));
        let credential = crate::catalog_tests::seal_catalog(&access, "");
        crate::catalog_tests::insert(&self.env.db, "musicbrainz", &mb.uri(), &credential).await;
        self.env.jobs = self.env.jobs.with_catalog(access);
        (self, mb)
    }

    async fn sent_nothing(&self) {
        assert!(self.server.received_requests().await.unwrap().is_empty());
    }
}

#[tokio::test]
async fn an_album_stands_on_the_list_until_the_server_has_all_of_it() {
    let w = wishlist().await;
    let request = w.env.request_albums(w.id, &[OK_COMPUTER]).await;
    w.tracks(12).await;
    let report = w.env.run_submit().await;
    assert_eq!(report.items()[0].outcome, ItemOutcome::Succeeded);
    assert_eq!(
        report.items()[0].detail.as_deref(),
        Some("taken over by Starr"),
        "{report:?}"
    );
    assert_eq!(
        w.album(OK_COMPUTER).await.state,
        AcquisitionState::Submitted
    );
    w.sync().await;
    assert_eq!(w.env.state(request).await, RequestState::Submitted);

    w.arrives(OK_COMPUTER, 5).await;
    w.sync().await;
    assert_eq!(
        w.album(OK_COMPUTER).await.state,
        AcquisitionState::PartiallyAvailable
    );
    w.arrives(OK_COMPUTER, 12).await;
    w.sync().await;
    assert_eq!(w.env.state(request).await, RequestState::Available);
    let told = w.env.notified().await;
    assert!(
        told.contains(&NotificationKind::RequestAvailable),
        "{told:?}"
    );
    w.sent_nothing().await;
}

#[tokio::test]
async fn what_the_server_has_already_is_done_with_the_submission() {
    let w = wishlist().await;
    let request = w.env.request_albums(w.id, &[OK_COMPUTER, KID_A]).await;
    w.tracks(9).await;
    w.arrives(OK_COMPUTER, 9).await;
    w.env.run_submit().await;
    assert_eq!(
        w.album(OK_COMPUTER).await.state,
        AcquisitionState::Available
    );
    assert_eq!(w.album(KID_A).await.state, AcquisitionState::Submitted);
    assert_ne!(w.env.state(request).await, RequestState::Available);
    w.sent_nothing().await;
}

/// However long an album waits, Starr searches for nothing again: whatever
/// looks after albums nobody found must leave the wishlist alone.
#[tokio::test]
async fn an_old_wish_is_never_searched_for_again() {
    let w = wishlist().await;
    let request = w.env.request_albums(w.id, &[OK_COMPUTER]).await;
    w.env.run_submit().await;
    let events = w.env.db.request_events(request).await.unwrap().len();
    for days in [2, 8, 40, 400] {
        let then = (Utc::now() - TimeDelta::days(days))
            .format("%Y-%m-%dT%H:%M:%S%.3fZ")
            .to_string();
        sqlx::query(
            "UPDATE acquisition SET created_at = ?1, submitted_at = ?1, updated_at = ?1,
                 synced_at = ?1",
        )
        .bind(then)
        .execute(w.env.db.pool())
        .await
        .unwrap();
        w.env.run_submit().await;
        let report = w.sync().await;
        assert_eq!(report.items().len(), 1, "{report:?}");
        assert_eq!(report.items()[0].detail.as_deref(), Some("submitted"));
        assert_eq!(report.counter("searched_again"), Some(0));
        assert_eq!(report.counter("search_failed"), Some(0));
        // Nor is it ever "not found", in a journey or for the Inbox.
        assert_eq!(w.album(OK_COMPUTER).await.search, None);
        let requests = w.env.db.get_request(request).await.unwrap().unwrap();
        let brief = requests.items[0].acquisition.as_ref().unwrap();
        assert!(brief.wishlist);
        assert_eq!(brief.search, None);
    }
    let (repeats, unmonitored): (i64, bool) = sqlx::query_as(
        "SELECT search_count + search_failures, source_unmonitored FROM acquisition",
    )
    .fetch_one(w.env.db.pool())
    .await
    .unwrap();
    assert_eq!((repeats, unmonitored), (0, false));
    // Asked anyway, it searches nothing.
    let list = crate::adapters::AnySource::Wishlist(crate::wishlist::Wishlist::new(
        std::collections::BTreeMap::new(),
    ));
    let (artist, album) = (uuid::Uuid::from_u128(1), uuid::Uuid::from_u128(2));
    assert!(!list.search_album_again(artist, album).await.unwrap());
    let album = w.album(OK_COMPUTER).await;
    assert_eq!(album.state, AcquisitionState::Submitted);
    assert_eq!(album.source_message, None);
    assert_eq!(album.last_error, None);
    assert_eq!(
        w.env.db.request_events(request).await.unwrap().len(),
        events
    );
    assert_eq!(w.env.notified().await, vec![]);
    w.sent_nothing().await;
}

/// The checks of every service and the reading of source lists pass it by.
#[tokio::test]
async fn it_is_no_service_to_check() {
    let w = wishlist().await;
    let ids = w.env.db.service_ids().await.unwrap();
    assert_eq!(ids, [w.navidrome]);
    assert!(w.env.db.get_service(w.id).await.unwrap().is_none());
    let listed = w.env.db.list_services().await.unwrap();
    assert!(listed.iter().all(|s| s.id != w.id));
    // A new key: the services need their credential again, it has none.
    w.env
        .db
        .mark_credentials_unreadable(
            starr_core::adapters::SecretClass::ServiceCredential,
            "age1other",
            "credentials_unreadable",
            Utc::now(),
        )
        .await
        .unwrap();
    let outages = w.env.db.service_outages().await.unwrap();
    assert!(outages.iter().all(|o| o.service_id != w.id), "{outages:?}");
    w.env.request_albums(w.id, &[OK_COMPUTER]).await;
    w.env.run_submit().await;
    assert_eq!(
        w.album(OK_COMPUTER).await.state,
        AcquisitionState::Submitted
    );
}

/// Follows and the artist page store albums without their tracks. A server
/// caught in the middle of its scan must not make such an album complete:
/// its tracks are read once when it turns up.
#[tokio::test]
async fn half_an_album_nobody_counted_is_not_the_album() {
    let w = wishlist().await;
    let request = w.env.request_albums(w.id, &[OK_COMPUTER]).await;
    w.tracks(1).await;
    sqlx::query("UPDATE catalog_item SET metadata = '{}' WHERE kind = 'album'")
        .execute(w.env.db.pool())
        .await
        .unwrap();
    w.env.run_submit().await;
    w.arrives(OK_COMPUTER, 5).await;
    // MusicBrainz cannot be asked: nobody is told that it is ready.
    w.sync().await;
    assert_eq!(
        w.album(OK_COMPUTER).await.state,
        AcquisitionState::PartiallyAvailable
    );

    let (w, mb) = w.musicbrainz().await;
    w.sync().await;
    assert_eq!(
        w.album(OK_COMPUTER).await.state,
        AcquisitionState::PartiallyAvailable
    );
    let asked = mb.received_requests().await.unwrap().len();
    assert_eq!(asked, 2, "the album and its counted release");
    w.sync().await;
    assert_eq!(mb.received_requests().await.unwrap().len(), asked, "cached");
    w.arrives(OK_COMPUTER, 12).await;
    w.sync().await;
    assert_eq!(w.env.state(request).await, RequestState::Available);
    assert_eq!(mb.received_requests().await.unwrap().len(), asked, "kept");
    w.sent_nothing().await;
}

/// A count stored by an odd edition does not hold the album back: it is read
/// again when the server has fewer tracks, and kept while that fails.
#[tokio::test]
async fn an_album_stuck_at_an_odd_count_is_counted_again() {
    let w = wishlist().await;
    let request = w.env.request_albums(w.id, &[OK_COMPUTER]).await;
    w.tracks(17).await;
    w.env.run_submit().await;
    w.arrives(OK_COMPUTER, 12).await;
    w.sync().await;
    assert_eq!(
        w.album(OK_COMPUTER).await.state,
        AcquisitionState::PartiallyAvailable
    );
    let there = w.album(OK_COMPUTER).await.tracks.unwrap();
    assert_eq!((there.have, there.total), (12, 17));
    let (w, _mb) = w.musicbrainz().await;
    w.sync().await;
    assert_eq!(w.env.state(request).await, RequestState::Available);
    w.sent_nothing().await;
}
