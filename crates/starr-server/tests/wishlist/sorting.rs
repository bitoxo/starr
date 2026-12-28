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

/// Removed with everything in it.
struct Dir(PathBuf);

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

impl Setup {
    /// `MusicBrainz` has one edition of OK Computer, with four tracks.
    async fn one_edition(&self) {
        let credit = json!([{ "name": "Radiohead", "joinphrase": "",
                              "artist": { "id": RADIOHEAD, "name": "Radiohead" } }]);
        let tracks: Vec<Value> = (1..=TRACKS)
            .map(|n| {
                json!({ "id": format!("00000000-0000-4000-8000-{n:012}"), "position": n,
                        "title": format!("Tone {n}x"), "length": null, "artist-credit": credit,
                        "recording": { "id": format!("00000000-0000-4000-9000-{n:012}") } })
            })
            .collect();
        Mock::given(path("/ws/2/release"))
            .and(query_param("release-group", OK_COMPUTER))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "release-count": 1, "release-offset": 0,
                "releases": [{ "id": "00000000-0000-4000-a000-000000000001",
                    "title": "OK Computer", "status": "Official", "date": "1997-06-16",
                    "country": "GB", "barcode": null,
                    "release-group": { "id": OK_COMPUTER, "artist-credit": credit },
                    "media": [{ "position": 1, "format": "CD", "tracks": tracks }] }],
            })))
            .with_priority(1)
            .mount(&self.m.mb)
            .await;
    }
}

/// An adapter's delivery: files with these names, then the mark.
fn bring(folder: &Path, name: impl Fn(u32) -> String) {
    let tone =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../starr-audio/tests/fixtures/tone.flac");
    fs::create_dir(folder).unwrap();
    for n in 1..=TRACKS {
        fs::copy(&tone, folder.join(name(n))).unwrap();
    }
    fs::write(folder.join(".done"), "").unwrap();
}

async fn rounds(sorter: &mut Sorter) {
    for _ in 0..4 {
        sorter.round(&CancellationToken::new()).await.unwrap();
    }
}

#[tokio::test]
async fn an_album_goes_through_starrs_sorter_into_the_music_folder() {
    let s = interface::setup().await;
    s.waits(OK_COMPUTER).await;
    s.one_edition().await;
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
        key: Some(key.into()),
        key_file: None,
        incoming: folders.incoming.clone(),
        music: folders.music.clone(),
        bin: folders.bin.clone(),
        set_up: false,
        healthcheck: false,
    };
    let timing = Timing {
        poll: Duration::ZERO,
        settle: Duration::ZERO,
        details: Duration::ZERO,
        missing: Duration::ZERO,
        ..Timing::default()
    };
    let tagger = Tagger::new(env!("CARGO_BIN_EXE_starr").into());
    let mut sorter = Sorter::with(&settings, tagger, timing).unwrap();
    rounds(&mut sorter).await;
    let services = s.admin(get(interface::SERVICES)).await;
    let ours = services.body.as_array().unwrap().iter();
    let ours: Vec<_> = ours.filter(|x| x["role"] == "sorter").collect();
    assert_eq!(ours[0]["state"], "connected", "{}", services.raw);

    // The admin's own files, but of another album: they stay, and the admin
    // hears why. Taken away, the album is with the adapter again.
    let own = folders.incoming.join("own").join(order.to_string());
    bring(&own, |n| format!("0{n} - Something else {n}.flac"));
    rounds(&mut sorter).await;
    let entry = s.entry("OK Computer").await;
    assert_eq!(entry["whereabouts"]["station"], "went_wrong", "{entry}");
    assert_eq!(entry["report"]["code"], "wrong_album");
    fs::remove_dir_all(&own).unwrap();
    rounds(&mut sorter).await;

    let folder = folders.incoming.join(order.to_string());

    // Another album first: it goes back to the adapter, which hears why.
    assert_eq!(ids(&s.wanted(&adapter, None).await), [order]);
    bring(&folder, |n| format!("0{n} - Something else {n}.flac"));
    let delivered = json!({ "status": "delivered" });
    s.reported(&adapter, order, delivered.clone(), "open").await;
    rounds(&mut sorter).await;
    assert!(!folder.exists());
    let page = s.wanted(&adapter, None).await;
    assert_eq!(
        page["orders"][0]["again"]["reason"], "wrong_album",
        "{page}"
    );

    // Then the right one.
    bring(&folder, |n| format!("0{n} - Tone {n}x.flac"));
    s.reported(&adapter, order, delivered, "open").await;
    rounds(&mut sorter).await;
    let at = s.entry("OK Computer").await["whereabouts"].clone();
    assert_eq!(at["station"], "waiting_for_server", "{at}");
    let album = fs::read_dir(folders.music.join("Radiohead/OK Computer (1997)")).unwrap();
    assert_eq!(album.count(), 4);
    assert!(!folder.exists());
    let path = format!("{WANTED}/{order}");
    let res = s.send(as_service(get(&path), &adapter)).await;
    assert_eq!(res.status, StatusCode::NOT_FOUND);

    // The admin says it is the wrong one after all: other files for it are
    // not called sorted while its tracks are there.
    let wrong = post(
        &format!("/api/v1/admin/acquisitions/{order}/wrong-album"),
        json!({}),
    );
    let res = s.admin(wrong).await;
    assert!(res.status.is_success(), "{}", res.raw);
    bring(&own, |n| format!("0{n} - Tone {n}x.flac"));
    rounds(&mut sorter).await;
    assert_eq!(
        s.entry("OK Computer").await["report"]["code"],
        "already_there"
    );
    // Only the music server ends the request.
    assert_eq!(s.journey(&s.noah).await["state"], "submitted");
    s.scan(&[(OK_COMPUTER, 40)]).await;
    assert_eq!(s.journey(&s.noah).await["state"], "available");
}
