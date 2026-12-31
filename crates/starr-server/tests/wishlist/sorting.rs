//! Starr's own sorter against the real server: from the files of a service
//! to the music folder, and what Starr makes of its reports.
#![cfg(unix)]

use super::interface::{WANTED, as_service, ids};
use super::*;
use starr_server::config::SortSettings;
use starr_server::sorter::{Sorter, Timing, set_up};
use starr_sort::{Folders, Tagger};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;
use tokio::net::TcpListener;
use tokio_util::sync::CancellationToken;
use wiremock::matchers::{path, query_param};
use wiremock::{Mock, ResponseTemplate};

const TRACKS: u32 = 4;
/// The editions of OK Computer; they differ in the last track.
pub const FIRST: &str = "00000000-0000-4000-a000-000000000001";
pub const SECOND: &str = "00000000-0000-4000-a000-000000000002";

/// Removed with everything in it.
pub struct Dir(PathBuf);

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// A release of OK Computer with four tracks; the last of number 1 is its
/// own.
pub fn release(at: u32, id: &str) -> Value {
    let credit = json!([{ "name": "Radiohead", "joinphrase": "",
                          "artist": { "id": RADIOHEAD, "name": "Radiohead" } }]);
    let tracks: Vec<Value> = (1..=TRACKS)
        .map(|n| {
            let (own, title) = match (at, n) {
                (1, TRACKS) => (100, "Something of its own".to_owned()),
                _ => (0, format!("Tone {n}x")),
            };
            json!({ "id": format!("0000000{at}-0000-4000-8000-{n:012}"), "position": n,
                    "title": title, "length": null, "artist-credit": credit,
                    "recording": { "id": format!("00000000-0000-4000-9000-{:012}", own + n) } })
        })
        .collect();
    json!({ "id": id, "title": "OK Computer", "status": "Official",
            "date": if at == 0 { "1997-06-16" } else { "1997-07-01" },
            "country": if at == 0 { "GB" } else { "JP" }, "barcode": null,
            "release-group": { "id": OK_COMPUTER, "artist-credit": credit },
            "media": [{ "position": 1, "format": "CD", "tracks": tracks }] })
}

impl Setup {
    /// `MusicBrainz` has the first `editions` of OK Computer, each with four
    /// tracks.
    async fn editions(&self, editions: usize) {
        let releases: Vec<Value> = (0..)
            .zip(&[FIRST, SECOND][..editions])
            .map(|(at, id)| release(at, id))
            .collect();
        Mock::given(path("/ws/2/release"))
            .and(query_param("release-group", OK_COMPUTER))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "release-count": editions, "release-offset": 0, "releases": releases,
            })))
            .with_priority(2)
            .mount(&self.m.mb)
            .await;
    }

    /// Instead, it has these.
    pub async fn only_editions(&self, releases: Vec<Value>) {
        Mock::given(path("/ws/2/release"))
            .and(query_param("release-group", OK_COMPUTER))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "release-count": releases.len(), "release-offset": 0, "releases": releases,
            })))
            .with_priority(1)
            .mount(&self.m.mb)
            .await;
    }

    /// Instead, it has so many of the same tracks that each fills a page.
    async fn pages_of_editions(&self, pages: u32) {
        Mock::given(path("/ws/2/release"))
            .and(query_param("release-group", OK_COMPUTER))
            .respond_with(move |request: &wiremock::Request| {
                let mut query = request.url.query_pairs();
                let offset = query.find(|(name, _)| name == "offset").unwrap().1;
                let id = format!("00000000-0000-4000-b000-{offset:0>12}");
                let releases = [release(0, &id)];
                ResponseTemplate::new(200).set_body_json(json!({
                    "release-count": pages, "release-offset": 0, "releases": releases,
                }))
            })
            .with_priority(1)
            .mount(&self.m.mb)
            .await;
    }
}

/// Starr with an adapter and its own sorter, which has folders of its own,
/// and OK Computer on the wishlist.
pub struct Shop {
    pub s: Setup,
    pub order: i64,
    pub adapter: String,
    pub key: String,
    pub folders: Folders,
    pub sorter: Sorter,
    settings: SortSettings,
    _dir: Dir,
}

fn start(settings: &SortSettings) -> Sorter {
    let timing = Timing {
        poll: Duration::ZERO,
        settle: Duration::ZERO,
        details: Duration::ZERO,
        missing: Duration::ZERO,
        idle: Duration::ZERO,
        ..Timing::default()
    };
    let tagger = Tagger::new(env!("CARGO_BIN_EXE_starr").into());
    Sorter::with(settings, tagger, timing).unwrap()
}

pub async fn shop(editions: usize) -> Shop {
    let s = interface::setup().await;
    s.waits(OK_COMPUTER).await;
    s.editions(editions).await;
    let order = s.order("OK Computer").await;
    let (_, adapter) = s.new_service("First", "adapter").await;
    let (_, key) = s.new_service("Sorter", "sorter").await;
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let state = s.m.env.app.state.clone();
    tokio::spawn(starr_server::serve(listener, state, std::future::pending()));

    let dir = Dir(std::env::temp_dir().join(format!("starr-sorting-{}", uuid::Uuid::new_v4())));
    let folders = Folders {
        incoming: dir.0.join("incoming"),
        music: dir.0.join("music"),
        bin: dir.0.join("bin"),
    };
    for folder in [&folders.incoming, &folders.music, &folders.bin] {
        fs::create_dir_all(folder).unwrap();
    }
    set_up(&folders).unwrap();
    let settings = SortSettings {
        url: Some(url.parse().unwrap()),
        key: Some(key.clone().into()),
        key_file: None,
        incoming: folders.incoming.clone(),
        music: folders.music.clone(),
        bin: folders.bin.clone(),
        set_up: false,
        healthcheck: false,
    };
    let sorter = start(&settings);
    Shop {
        s,
        order,
        adapter,
        key,
        folders,
        sorter,
        settings,
        _dir: dir,
    }
}

impl Shop {
    pub fn incoming(&self) -> PathBuf {
        self.folders.incoming.join(self.order.to_string())
    }

    /// The adapter brings files with these names and says so.
    pub async fn deliver(&self, tracks: u32, name: impl Fn(u32) -> String) {
        bring(&self.incoming(), tracks, name);
        let delivered = json!({ "status": "delivered" });
        self.s
            .reported(&self.adapter, self.order, delivered, "open")
            .await;
    }

    /// The sorter looks for what services left at its start.
    pub async fn restarted(&mut self) {
        self.sorter = start(&self.settings);
        self.rounds().await;
    }

    /// Everything decided about its deliveries, in order, as an admin reads
    /// it at the request.
    pub async fn decisions(&self) -> Value {
        let mut all = Vec::new();
        for delivery in self.deliveries().await.as_array().unwrap() {
            all.extend(delivery["decisions"].as_array().unwrap().clone());
        }
        all.into()
    }

    pub async fn deliveries(&self) -> Value {
        let request = self.s.my_requests(&self.s.noah).await[0]["id"].clone();
        let path = format!("/api/v1/admin/requests/{request}");
        let res = self.s.admin(get(&path)).await;
        assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
        res.body["deliveries"].clone()
    }

    pub async fn rounds(&mut self) {
        for _ in 0..4 {
            self.sorter.round(&CancellationToken::new()).await.unwrap();
        }
    }
}

/// The file names of the right album.
pub fn right(n: u32) -> String {
    format!("0{n} - Tone {n}x.flac")
}

/// Those of another one.
pub fn other(n: u32) -> String {
    let titles = ["Something", "Else", "Entirely", "Here"];
    format!("0{n} - {}.flac", titles[n as usize % 4])
}

/// Files with these names, then the mark.
pub fn bring(folder: &Path, tracks: u32, name: impl Fn(u32) -> String) {
    let tone =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../starr-audio/tests/fixtures/tone.flac");
    fs::create_dir_all(folder).unwrap();
    for n in 1..=tracks {
        fs::write(folder.join(name(n)), like(&tone, &name(n))).unwrap();
    }
    fs::write(folder.join(".done"), "").unwrap();
}

/// `tone` with other audio for each name: its header names another checksum.
/// Files of the same name are the same.
fn like(tone: &Path, name: &str) -> Vec<u8> {
    let mut bytes = fs::read(tone).unwrap();
    for (at, byte) in name.bytes().enumerate() {
        // The last 16 bytes of STREAMINFO.
        let place = &mut bytes[26 + at % 16];
        *place = place.wrapping_mul(31).wrapping_add(byte);
    }
    bytes
}

#[tokio::test]
async fn an_album_goes_through_starrs_sorter_into_the_music_folder() {
    let mut shop = shop(1).await;
    let order = shop.order;
    shop.rounds().await;
    let s = &shop.s;
    let services = s.admin(get(interface::SERVICES)).await;
    let ours = services.body.as_array().unwrap().iter();
    let ours: Vec<_> = ours.filter(|x| x["role"] == "sorter").collect();
    assert_eq!(ours[0]["state"], "connected", "{}", services.raw);

    // The admin's own files, but of another album: they stay, and the admin
    // hears why. Taken away, the album is with the adapter again.
    let own = shop.folders.incoming.join("own").join(order.to_string());
    bring(&own, TRACKS, other);
    shop.rounds().await;
    let s = &shop.s;
    let entry = s.entry("OK Computer").await;
    assert_eq!(entry["whereabouts"]["station"], "went_wrong", "{entry}");
    assert_eq!(entry["report"]["code"], "wrong_album");
    fs::remove_dir_all(&own).unwrap();
    shop.rounds().await;
    let s = &shop.s;

    let folder = shop.incoming();

    // Another album first: it goes back to the adapter, which hears why.
    assert_eq!(ids(&s.wanted(&shop.adapter, None).await), [order]);
    shop.deliver(TRACKS, other).await;
    shop.rounds().await;
    let s = &shop.s;
    assert!(!folder.exists());
    let page = s.wanted(&shop.adapter, None).await;
    assert_eq!(
        page["orders"][0]["again"]["reason"], "wrong_album",
        "{page}"
    );

    // Then the right one.
    shop.deliver(TRACKS, right).await;
    shop.rounds().await;
    let s = &shop.s;
    let at = s.entry("OK Computer").await["whereabouts"].clone();
    assert_eq!(at["station"], "waiting_for_server", "{at}");
    let album = fs::read_dir(shop.folders.music.join("Radiohead/OK Computer (1997)")).unwrap();
    assert_eq!(album.count(), 4);
    assert!(!folder.exists());
    let path = format!("{WANTED}/{order}");
    let res = s.send(as_service(get(&path), &shop.adapter)).await;
    assert_eq!(res.status, StatusCode::NOT_FOUND);

    // The admin says it is the wrong one after all: other files for it are
    // not called sorted while its tracks are there.
    let wrong = post(
        &format!("/api/v1/admin/acquisitions/{order}/wrong-album"),
        json!({}),
    );
    let res = s.admin(wrong).await;
    assert!(res.status.is_success(), "{}", res.raw);
    bring(&own, TRACKS, right);
    shop.rounds().await;
    let s = &shop.s;
    assert_eq!(
        s.entry("OK Computer").await["report"]["code"],
        "already_there"
    );
    // The music server shows the wrong one: only the admin can say that it
    // was right.
    s.scan(&[(OK_COMPUTER, 40)]).await;
    assert_eq!(s.journey(&s.noah).await["state"], "submitted");
    assert_eq!(s.mark("OK Computer").await.status, StatusCode::NO_CONTENT);
    assert_eq!(s.journey(&s.noah).await["state"], "available");
}

#[tokio::test]
async fn an_album_with_many_editions_is_sorted_even_if_not_all_can_be_read() {
    for pages in [12, 13] {
        let mut shop = shop(1).await;
        shop.s.pages_of_editions(pages).await;
        shop.deliver(TRACKS, right).await;
        shop.rounds().await;
        let entry = shop.s.entry("OK Computer").await;
        assert_eq!(
            entry["whereabouts"]["station"], "waiting_for_server",
            "{pages}: {entry}"
        );
        let decided = shop.decisions().await;
        if pages == 12 {
            // They all have the same tracks.
            assert_eq!(decided, json!([]));
        } else {
            assert_eq!(decided[0]["kind"], "several_editions", "{decided}");
            assert_eq!(decided[0]["allKnown"], false);
        }
    }
}

/// All services share what may be asked of `MusicBrainz` in a minute.
#[tokio::test]
async fn reading_many_editions_counts_for_more_and_is_for_the_sorter() {
    let shop = shop(1).await;
    shop.s.pages_of_editions(12).await;
    let path = format!("{WANTED}/{}", shop.order);
    let read = async |key: &str| shop.s.send(as_service(get(&path), key)).await;
    let editions = |res: &TestResponse| {
        let listed = res.body["editions"].as_array().unwrap().len();
        (listed, res.body["editionsComplete"].as_bool().unwrap())
    };
    let res = read(&shop.adapter).await;
    assert_eq!(editions(&res), (3, false), "{}", res.raw);

    shop.deliver(TRACKS, right).await;
    let res = read(&shop.key).await;
    assert_eq!(editions(&res), (12, true), "{}", res.raw);
    let res = read(&shop.key).await;
    assert_eq!(res.status, StatusCode::TOO_MANY_REQUESTS, "{}", res.raw);
    shop.s
        .m
        .env
        .app
        .clock
        .advance(chrono::TimeDelta::minutes(1));
    assert_eq!(editions(&read(&shop.key).await), (12, true));
    // Each page was asked for once.
    let asked = shop.s.m.mb.received_requests().await.unwrap();
    let asked = asked.iter().filter(|r| r.url.path() == "/ws/2/release");
    assert_eq!(asked.count(), 12);
}

#[tokio::test]
async fn reading_many_editions_goes_on_where_it_failed() {
    let shop = shop(1).await;
    Mock::given(path("/ws/2/release"))
        .and(query_param("offset", "7"))
        .respond_with(ResponseTemplate::new(500))
        .up_to_n_times(1)
        .with_priority(1)
        .mount(&shop.s.m.mb)
        .await;
    shop.s.pages_of_editions(12).await;
    shop.deliver(TRACKS, right).await;
    let path = format!("{WANTED}/{}", shop.order);
    let read = async || shop.s.send(as_service(get(&path), &shop.key)).await;
    let res = read().await;
    assert_eq!(res.status, StatusCode::SERVICE_UNAVAILABLE, "{}", res.raw);
    shop.s
        .m
        .env
        .app
        .clock
        .advance(chrono::TimeDelta::minutes(1));
    let res = read().await;
    assert_eq!(res.body["editionsComplete"], true, "{}", res.raw);
    let asked = shop.s.m.mb.received_requests().await.unwrap();
    let asked = asked.iter().filter(|r| r.url.path() == "/ws/2/release");
    assert_eq!(asked.count(), 13);
}

/// From the withdrawn order to the folder that is out of the way, with the
/// real answers of Starr.
#[tokio::test]
async fn half_an_album_of_a_withdrawn_order_is_set_aside() {
    let mut shop = shop(1).await;
    // As if the sorter had been there before the album was wanted.
    shop.s
        .sql("UPDATE acquisition_service SET created_at = '2020-01-01T00:00:00.000Z'")
        .await;
    let folder = shop.incoming();
    bring(&folder, 2, right);
    fs::remove_file(folder.join(".done")).unwrap();
    let loading = json!({ "status": "downloading" });
    let (s, order) = (&shop.s, shop.order);
    s.reported(&shop.adapter, order, loading, "open").await;
    shop.rounds().await;
    assert!(folder.exists(), "it is loading");
    shop.s
        .sql("UPDATE acquisition SET state = 'cancelled'")
        .await;
    shop.restarted().await;
    assert!(!folder.exists());
    let aside = fs::read_dir(shop.folders.incoming.join(".starr-returned")).unwrap();
    let aside: Vec<_> = aside.map(|entry| entry.unwrap().path()).collect();
    assert_eq!(aside.len(), 1, "{aside:?}");
    assert_eq!(fs::read_dir(&aside[0]).unwrap().count(), 2);
}
