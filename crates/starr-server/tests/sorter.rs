//! `starr sort` against a small fake of the interface it speaks to, with
//! real folders and the real binary as the child that reads and writes tags.
#![cfg(unix)]
#![allow(clippy::unwrap_used)]

use std::collections::BTreeMap;
use std::fs;
use std::io::{BufRead, BufReader};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use starr_server::config::SortSettings;
use starr_server::sorter::{Sorter, Stop, Timing, set_up};
use starr_sort::{Folders, Tagger};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;
use wiremock::{Mock, MockServer, Request, Respond, ResponseTemplate, matchers};

const STARR: &str = env!("CARGO_BIN_EXE_starr");
const KEY: &str = "key-that-nobody-may-see";
/// The rounds of a test follow each other at once.
const NOW: Timing = Timing {
    poll: Duration::ZERO,
    settle: Duration::ZERO,
    own: Duration::ZERO,
    missing: Duration::from_hours(1),
    whole_list: Duration::from_hours(12),
    details: Duration::ZERO,
};

/// What the fake knows and was told.
#[derive(Default)]
struct Fake {
    /// Orders of the sorter: their status, and how many tracks there are.
    orders: BTreeMap<i64, Option<&'static str>>,
    hellos: Vec<Value>,
    /// Order and body.
    reports: Vec<(i64, Value)>,
    /// Orders the sorter may take although nobody delivered them.
    open: Vec<i64>,
    /// Orders whose editions cannot be read.
    unknown: Vec<i64>,
    /// Statuses a report of which is lost: Starr goes away before it.
    lose: Vec<&'static str>,
    /// Statuses a report of which is taken, but its answer is lost.
    deaf: Vec<&'static str>,
    /// Statuses a report of which is answered "withdrawn".
    withdraw: Vec<&'static str>,
    /// One answer instead of the next one.
    instead: Option<ResponseTemplate>,
    /// Whether `incoming/<id>` was there at each `returned`.
    there_at_return: Vec<bool>,
    incoming: PathBuf,
    version: Option<u32>,
    role: Option<&'static str>,
}

#[derive(Clone)]
struct Shared(Arc<Mutex<Fake>>);

const TRACKS: u32 = 4;

fn album_id(order: i64) -> Uuid {
    Uuid::from_u128(1_000 + u128::try_from(order).unwrap())
}

fn order_json(id: i64, status: Option<&str>) -> Value {
    json!({
        "id": id, "releaseGroup": album_id(id), "artist": "Nobody", "title": format!("Tones {id}"),
        "primaryType": "album", "secondaryTypes": [], "releaseDate": "2020-02-01",
        "releaseDatePrecision": "month", "released": true, "tracks": TRACKS, "tracksOnServer": 0,
        "quality": "best", "status": status, "again": null,
    })
}

fn details_json(id: i64, status: Option<&str>, version: u32) -> Value {
    let base = u128::try_from(id).unwrap() * 100;
    let track = |at: u32| {
        json!({
            "id": Uuid::from_u128(base + u128::from(at)),
            "recording": Uuid::from_u128(base + 50 + u128::from(at)),
            "position": at, "title": format!("Tone {at}x"), "lengthMs": null, "artists": [],
        })
    };
    json!({
        "version": version, "order": order_json(id, status),
        "artists": [{ "id": Uuid::from_u128(3), "name": "Nobody", "join": "" }],
        "editions": [{
            "id": Uuid::from_u128(base), "title": "Tones", "date": "2020", "country": null,
            "status": "Official", "barcode": null, "tracks": TRACKS,
            "media": [{ "position": 1, "format": "CD",
                "tracks": (1..=TRACKS).map(track).collect::<Vec<_>>() }],
        }],
        "editionsComplete": true,
    })
}

impl Respond for Shared {
    fn respond(&self, request: &Request) -> ResponseTemplate {
        let mut fake = self.0.lock().unwrap();
        if let Some(answer) = fake.instead.take() {
            return answer;
        }
        let key = request.headers.get("authorization").unwrap();
        if key != format!("Bearer {KEY}").as_str() {
            return ResponseTemplate::new(401);
        }
        let ok = |body: Value| ResponseTemplate::new(200).set_body_json(body);
        let version = fake.version.unwrap_or(2);
        let body: Value = serde_json::from_slice(&request.body).unwrap_or_default();
        let path = request
            .url
            .path()
            .strip_prefix("/api/v1/acquisition/")
            .unwrap();
        if path == "hello" {
            fake.hellos.push(body);
            let role = fake.role.unwrap_or("sorter");
            return ok(
                json!({ "version": version, "name": "Mine", "role": role, "paused": false }),
            );
        }
        if path == "wanted" {
            let since = request.url.query().is_some();
            let orders = fake.orders.iter().filter(|_| !since);
            let orders: Vec<_> = orders
                .map(|(id, status)| order_json(*id, *status))
                .collect();
            return ok(json!({ "version": version, "orders": orders, "next": "1", "more": false }));
        }
        if path == "open" {
            return ok(json!({ "version": version, "ids": fake.open }));
        }
        let mut parts = path.split('/').skip(1);
        let id: i64 = parts.next().unwrap().parse().unwrap();
        if body["status"] == "sorting" && fake.open.contains(&id) {
            fake.open.retain(|open| *open != id);
            fake.orders.insert(id, None);
        }
        let Some(&status) = fake.orders.get(&id) else {
            return ResponseTemplate::new(404);
        };
        if parts.next().is_none() {
            if fake.unknown.contains(&id) {
                return ResponseTemplate::new(503);
            }
            return ok(details_json(id, status, version));
        }
        let reported = body["status"].as_str().unwrap().to_owned();
        if let Some(at) = fake.lose.iter().position(|lost| *lost == reported) {
            fake.lose.remove(at);
            return ResponseTemplate::new(502);
        }
        if fake.withdraw.contains(&reported.as_str()) {
            fake.orders.remove(&id);
            return ok(json!({ "order": "withdrawn" }));
        }
        let status = match reported.as_str() {
            "sorting" => Some("sorting"),
            "unclear" => Some("unclear"),
            "rejected" => Some("rejected"),
            "returned" => {
                let there = fake.incoming.join(id.to_string()).exists();
                fake.there_at_return.push(there);
                None
            }
            _ => None,
        };
        match status {
            Some(status) => fake.orders.insert(id, Some(status)),
            None => fake.orders.remove(&id),
        };
        fake.reports.push((id, body));
        if let Some(at) = fake.deaf.iter().position(|lost| *lost == reported) {
            fake.deaf.remove(at);
            return ResponseTemplate::new(502);
        }
        ok(json!({ "order": "open" }))
    }
}

struct Bench {
    dir: PathBuf,
    server: MockServer,
    fake: Shared,
}

impl Drop for Bench {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

impl Bench {
    async fn new() -> Self {
        let dir = std::env::temp_dir().join(format!("starr-sorter-{}", Uuid::new_v4()));
        for folder in ["incoming", "music", "bin"] {
            fs::create_dir_all(dir.join(folder)).unwrap();
        }
        let fake = Shared(Arc::new(Mutex::new(Fake {
            incoming: dir.join("incoming"),
            ..Fake::default()
        })));
        let server = MockServer::start().await;
        Mock::given(matchers::any())
            .respond_with(fake.clone())
            .mount(&server)
            .await;
        let bench = Self { dir, server, fake };
        set_up(&bench.folders()).unwrap();
        bench
    }

    fn folders(&self) -> Folders {
        Folders {
            incoming: self.dir.join("incoming"),
            music: self.dir.join("music"),
            bin: self.dir.join("bin"),
        }
    }

    fn settings(&self) -> SortSettings {
        let folders = self.folders();
        SortSettings {
            url: Some(self.server.uri().parse().unwrap()),
            key: Some(KEY.into()),
            key_file: None,
            incoming: folders.incoming,
            music: folders.music,
            bin: folders.bin,
            set_up: false,
            healthcheck: false,
        }
    }

    fn sorter_with(&self, timing: Timing) -> Sorter {
        Sorter::with(&self.settings(), Tagger::new(STARR.into()), timing).unwrap()
    }

    fn sorter(&self) -> Sorter {
        self.sorter_with(NOW)
    }

    fn fake<T>(&self, with: impl FnOnce(&mut Fake) -> T) -> T {
        with(&mut self.fake.0.lock().unwrap())
    }

    fn put(&self, path: &str, bytes: &[u8]) {
        let path = self.dir.join("incoming").join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, bytes).unwrap();
    }

    /// Files of the album and the mark, as an adapter brings them, and
    /// Starr hears of it.
    fn deliver(&self, order: i64, tracks: impl IntoIterator<Item = u32>) {
        for at in tracks {
            self.put(&format!("{order}/0{at} - Tone {at}x.flac"), &tone());
        }
        self.mark(order);
        self.fake(|fake| fake.orders.insert(order, Some("delivered")));
    }

    fn mark(&self, order: i64) {
        self.put(&format!("{order}/.done"), b"");
    }

    fn is_there(&self, path: &str) -> bool {
        self.dir.join(path).exists()
    }

    /// The names below the album's folder.
    fn album(&self, order: i64) -> Vec<String> {
        let folder = format!("music/Nobody/Tones {order} (2020)");
        names(&self.dir.join(folder))
    }

    /// `(status, code)` of every report that was taken on the order.
    fn reported(&self, order: i64) -> Vec<(String, String)> {
        let text = |value: &Value| value.as_str().unwrap_or("").to_owned();
        self.fake(|fake| {
            let of_it = fake.reports.iter().filter(|(id, _)| *id == order);
            of_it
                .map(|(_, body)| (text(&body["status"]), text(&body["code"])))
                .collect()
        })
    }

    /// Statuses only.
    fn statuses(&self, order: i64) -> Vec<String> {
        self.reported(order)
            .into_iter()
            .map(|(status, _)| status)
            .collect()
    }

    fn command(&self, args: &[&str]) -> Command {
        let folders = self.folders();
        let mut command = Command::new(STARR);
        command
            .arg("sort")
            .args(args)
            .env_clear()
            .env("NO_COLOR", "1")
            // Of its own, for the health check.
            .env("TMPDIR", &self.dir)
            .env("STARR_SORT_URL", self.server.uri())
            .env("STARR_SORT_KEY", KEY)
            .env("STARR_SORT_INCOMING", folders.incoming)
            .env("STARR_SORT_MUSIC", folders.music)
            .env("STARR_SORT_BIN", folders.bin)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        command
    }
}

fn tone() -> Vec<u8> {
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("../starr-audio/tests/fixtures");
    fs::read(fixtures.join("tone.flac")).unwrap()
}

fn names(folder: &Path) -> Vec<String> {
    let Ok(entries) = fs::read_dir(folder) else {
        return Vec::new();
    };
    let mut names: Vec<_> = entries
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

/// Enough rounds for a delivery that lies ready.
async fn rounds(sorter: &mut Sorter) {
    for _ in 0..4 {
        round(sorter).await;
    }
}

async fn round(sorter: &mut Sorter) -> Duration {
    sorter.round(&CancellationToken::new()).await.unwrap()
}

const ALL: [&str; 4] = [
    "01 - Tone 1x.flac",
    "02 - Tone 2x.flac",
    "03 - Tone 3x.flac",
    "04 - Tone 4x.flac",
];

#[tokio::test]
async fn sorts_what_was_delivered_and_clears_up() {
    let bench = Bench::new().await;
    bench.deliver(42, 1..=4);
    let mut sorter = bench.sorter();
    rounds(&mut sorter).await;
    assert_eq!(bench.album(42), ALL);
    assert_eq!(bench.statuses(42), ["sorting", "sorted"]);
    assert!(!bench.is_there("incoming/42"));
    // No note of it stays behind.
    assert_eq!(names(&bench.dir.join("music/.starr-sort")), ["lock"]);
    let hellos = bench.fake(|fake| fake.hellos.clone());
    let version = starr_core::VERSION;
    assert_eq!(hellos, [json!({ "version": version, "state": "ready" })]);
}

#[tokio::test]
async fn waits_for_the_mark_and_for_files_that_still_grow() {
    let bench = Bench::new().await;
    bench.fake(|fake| fake.orders.insert(42, Some("delivered")));
    for at in 1..=4 {
        bench.put(&format!("42/0{at} - Tone {at}x.flac"), &tone());
    }
    let mut sorter = bench.sorter();
    rounds(&mut sorter).await;
    assert_eq!(bench.statuses(42), [""; 0]);

    // The mark came too early.
    let whole = tone();
    bench.mark(42);
    for part in 1..5 {
        bench.put("42/04 - Tone 4x.flac", &whole[..part * 100]);
        round(&mut sorter).await;
    }
    assert_eq!(bench.statuses(42), [""; 0]);
    bench.put("42/04 - Tone 4x.flac", &whole);
    rounds(&mut sorter).await;
    assert_eq!(bench.statuses(42), ["sorting", "sorted"]);
    assert_eq!(bench.album(42), ALL);
}

/// Starr goes away before each of the reports; once the same process goes
/// on, once a new one takes over.
#[tokio::test]
async fn nothing_is_lost_or_sorted_twice_when_starr_goes_away() {
    for restart in [false, true] {
        for lost in ["sorting", "sorted"] {
            let bench = Bench::new().await;
            bench.deliver(42, 1..=4);
            bench.fake(|fake| fake.lose.push(lost));
            let mut sorter = bench.sorter();
            round(&mut sorter).await;
            let wait = round(&mut sorter).await;
            assert!(wait > Duration::ZERO, "waits after an outage");
            let there = bench.album(42).len();
            assert_eq!(there, if lost == "sorted" { 4 } else { 0 });
            assert!(bench.is_there("incoming/42/.done"));
            if restart {
                sorter = bench.sorter();
            }
            rounds(&mut sorter).await;
            assert_eq!(bench.album(42), ALL, "{lost}");
            assert_eq!(bench.statuses(42).last().unwrap(), "sorted");
            assert_eq!(names(&bench.dir.join("music/Nobody")).len(), 1);
            assert!(!bench.is_there("incoming/42"));
        }
    }
}

#[tokio::test]
async fn an_outage_makes_the_pauses_longer_and_ends() {
    let bench = Bench::new().await;
    let mut sorter = bench.sorter();
    let mut waits = Vec::new();
    for _ in 0..3 {
        bench.fake(|fake| fake.instead = Some(ResponseTemplate::new(503)));
        waits.push(round(&mut sorter).await.as_secs());
    }
    assert_eq!(waits, [2, 4, 8]);
    assert_eq!(round(&mut sorter).await, Duration::ZERO);
}

#[tokio::test]
async fn waits_as_long_as_starr_asks() {
    let bench = Bench::new().await;
    let mut sorter = bench.sorter();
    round(&mut sorter).await;
    let slow = ResponseTemplate::new(429).insert_header("retry-after", "17");
    bench.fake(|fake| fake.instead = Some(slow));
    assert_eq!(round(&mut sorter).await, Duration::from_secs(17));
}

#[tokio::test]
async fn an_order_withdrawn_before_the_work_leaves_the_files_alone() {
    let bench = Bench::new().await;
    bench.deliver(42, 1..=4);
    bench.fake(|fake| fake.withdraw.push("sorting"));
    let mut sorter = bench.sorter();
    rounds(&mut sorter).await;
    assert_eq!(names(&bench.dir.join("incoming/42")).len(), 5);
    assert_eq!(bench.album(42), [""; 0]);
}

#[tokio::test]
async fn an_order_withdrawn_during_the_work_is_finished() {
    let bench = Bench::new().await;
    bench.deliver(42, 1..=4);
    bench.fake(|fake| fake.withdraw.push("sorted"));
    let mut sorter = bench.sorter();
    rounds(&mut sorter).await;
    assert_eq!(bench.album(42), ALL);
    assert!(!bench.is_there("incoming/42"));
    assert_eq!(bench.statuses(42), ["sorting"]);
}

#[tokio::test]
async fn another_album_goes_back_after_its_folder_is_out_of_the_way() {
    for restart in [false, true] {
        let bench = Bench::new().await;
        for at in 1..=4 {
            bench.put(&format!("42/0{at} - Something else {at}.flac"), &tone());
        }
        bench.deliver(42, []);
        bench.fake(|fake| fake.lose.push("returned"));
        let mut sorter = bench.sorter();
        round(&mut sorter).await;
        round(&mut sorter).await;
        // Set aside, and Starr does not know.
        assert!(!bench.is_there("incoming/42"));
        assert_eq!(bench.statuses(42), ["sorting"]);
        if restart {
            sorter = bench.sorter();
        }
        round(&mut sorter).await;
        let returned = ("returned".to_owned(), "wrong_album".to_owned());
        assert_eq!(bench.reported(42).last(), Some(&returned));
        assert_eq!(bench.fake(|fake| fake.there_at_return.clone()), [false]);
        let aside = bench.dir.join("incoming/.starr-returned");
        let kept = names(&aside);
        assert_eq!(kept.len(), 1);
        assert!(kept[0].contains("-42-") && !kept[0].starts_with("pending"));
        assert_eq!(names(&aside.join(&kept[0])).len(), 5);
    }
}

#[tokio::test]
async fn what_starr_does_not_take_back_returns_to_its_place() {
    let bench = Bench::new().await;
    bench.put("42/notes.txt", b"no music");
    bench.deliver(42, []);
    bench.fake(|fake| fake.withdraw.push("returned"));
    let mut sorter = bench.sorter();
    rounds(&mut sorter).await;
    assert_eq!(
        names(&bench.dir.join("incoming/42")),
        [".done", "notes.txt"]
    );
}

#[tokio::test]
async fn an_unclear_delivery_is_tried_again_only_when_it_is_marked_anew() {
    let bench = Bench::new().await;
    // One track twice.
    bench.put("42/01 - Tone 1x (1).flac", &tone());
    bench.put("42/extra/01 - Tone 1x.flac", &tone());
    bench.deliver(42, 1..=4);
    let mut sorter = bench.sorter();
    rounds(&mut sorter).await;
    rounds(&mut sorter).await;
    let reported = bench.reported(42);
    assert_eq!(reported.len(), 2, "{reported:?}");
    assert_eq!(reported[1].0, "unclear");
    assert_eq!(bench.album(42), [""; 0]);

    fs::remove_dir_all(bench.dir.join("incoming/42/extra")).unwrap();
    fs::remove_file(bench.dir.join("incoming/42/01 - Tone 1x (1).flac")).unwrap();
    rounds(&mut sorter).await;
    assert_eq!(bench.reported(42).len(), 2);
    fs::remove_file(bench.dir.join("incoming/42/.done")).unwrap();
    round(&mut sorter).await;
    bench.mark(42);
    rounds(&mut sorter).await;
    assert_eq!(bench.statuses(42).last().unwrap(), "sorted");
    assert_eq!(bench.album(42), ALL);
}

/// The same order comes again with the rest of the album.
#[tokio::test]
async fn an_album_can_come_in_parts() {
    let bench = Bench::new().await;
    bench.deliver(42, 1..=3);
    let mut sorter = bench.sorter();
    rounds(&mut sorter).await;
    let message = bench.fake(|fake| fake.reports[1].1["message"].clone());
    assert_eq!(message, "3 of 4 tracks. Missing: 1-4 Tone 4x");

    bench.deliver(42, [4]);
    let mut sorter = bench.sorter();
    rounds(&mut sorter).await;
    assert_eq!(bench.album(42), ALL);
    assert_eq!(
        bench.statuses(42),
        ["sorting", "sorted", "sorting", "sorted"]
    );
}

/// The answer to `sorted` got lost, so notes of the success are left; they
/// say nothing about the next delivery.
#[tokio::test]
async fn an_old_success_is_no_answer_to_a_new_delivery() {
    let bench = Bench::new().await;
    bench.deliver(42, 1..=3);
    bench.fake(|fake| fake.deaf.push("sorted"));
    let mut sorter = bench.sorter();
    rounds(&mut sorter).await;
    assert_eq!(names(&bench.dir.join("music/.starr-sort")).len(), 2);
    bench.deliver(42, [4]);
    let mut sorter = bench.sorter();
    rounds(&mut sorter).await;
    assert_eq!(bench.album(42), ALL);
    assert_eq!(bench.statuses(42).len(), 4);
}

#[tokio::test]
async fn files_must_be_at_rest_for_a_while() {
    let bench = Bench::new().await;
    bench.deliver(42, 1..=4);
    let settle = Duration::from_millis(300);
    let mut sorter = bench.sorter_with(Timing {
        poll: Duration::from_hours(1),
        settle,
        ..NOW
    });
    assert_eq!(round(&mut sorter).await, settle);
    assert_eq!(round(&mut sorter).await, settle);
    assert_eq!(bench.statuses(42), [""; 0]);
    tokio::time::sleep(settle).await;
    round(&mut sorter).await;
    assert_eq!(bench.statuses(42), ["sorting", "sorted"]);
}

#[tokio::test]
async fn files_that_are_no_part_of_the_album_stay_without_the_mark() {
    let bench = Bench::new().await;
    bench.put("42/booklet.pdf", b"pdf");
    bench.deliver(42, 1..=4);
    let mut sorter = bench.sorter();
    rounds(&mut sorter).await;
    rounds(&mut bench.sorter()).await;
    assert_eq!(names(&bench.dir.join("incoming/42")), ["booklet.pdf"]);
    // Named once, and the folder is not taken up again for it.
    assert_eq!(bench.statuses(42), ["sorting", "sorted"]);
    let message = bench.fake(|fake| fake.reports[1].1["message"].clone());
    assert_eq!(message, "Left in incoming: booklet.pdf");
    assert_eq!(bench.album(42), ALL);
}

#[tokio::test]
async fn a_delivery_that_never_comes_is_told_after_a_while() {
    let bench = Bench::new().await;
    bench.fake(|fake| {
        fake.orders.insert(42, Some("delivered"));
        // Not delivered, should Starr ever name such an order.
        fake.orders.insert(43, None);
    });
    let mut sorter = bench.sorter_with(Timing {
        missing: Duration::ZERO,
        ..NOW
    });
    rounds(&mut sorter).await;
    let rejected = ("rejected".to_owned(), "no_files".to_owned());
    assert_eq!(bench.reported(42), [rejected]);
    assert_eq!(bench.reported(43), []);
    // It came after all.
    for at in 1..=4 {
        bench.put(&format!("42/0{at} - Tone {at}x.flac"), &tone());
    }
    bench.mark(42);
    rounds(&mut sorter).await;
    assert_eq!(bench.album(42), ALL);
}

#[tokio::test]
async fn a_stop_comes_between_two_orders() {
    let bench = Bench::new().await;
    bench.deliver(42, 1..=4);
    bench.deliver(43, 1..=4);
    let mut sorter = bench.sorter();
    round(&mut sorter).await;
    let stop = CancellationToken::new();
    stop.cancel();
    sorter.round(&stop).await.unwrap();
    assert_eq!(bench.fake(|fake| fake.reports.len()), 0);
    // While the first is at work: it is finished, the second not begun.
    let stop = CancellationToken::new();
    let ask = async {
        while bench.statuses(42).is_empty() {
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
        stop.cancel();
    };
    let (result, ()) = tokio::join!(sorter.round(&stop), ask);
    result.unwrap();
    assert_eq!(bench.statuses(42), ["sorting", "sorted"]);
    assert_eq!(bench.statuses(43), [""; 0]);
}

impl Bench {
    /// Files the admin put there.
    fn own(&self, order: i64, name: &str) {
        for at in 1..=4 {
            self.put(&format!("{order}/0{at} - {name} {at}x.flac"), &tone());
        }
        self.mark(order);
    }
}

#[tokio::test]
async fn files_of_the_admin_are_taken_for_an_order_that_is_open() {
    let bench = Bench::new().await;
    bench.fake(|fake| fake.open = vec![42, 44]);
    bench.own(42, "Tone");
    // Not open: an adapter loads it, or nobody wants it.
    bench.own(43, "Tone");
    // Not finished.
    bench.put("44/01 - Tone 1x.flac", &tone());
    let mut sorter = bench.sorter();
    rounds(&mut sorter).await;
    assert_eq!(bench.album(42), ALL);
    assert_eq!(bench.statuses(42), ["sorting", "sorted"]);
    assert!(!bench.is_there("incoming/42"));
    assert_eq!(names(&bench.dir.join("incoming/43")).len(), 5);
    assert_eq!(names(&bench.dir.join("incoming/44")).len(), 1);
    assert_eq!((bench.reported(43), bench.reported(44)), (vec![], vec![]));
    assert_eq!(names(&bench.dir.join("incoming/.starr-returned")), [""; 0]);
}

/// An adapter makes the mark first and reports then.
#[tokio::test]
async fn files_nobody_reported_wait_longer() {
    let bench = Bench::new().await;
    bench.fake(|fake| fake.open.push(42));
    bench.own(42, "Tone");
    let mut sorter = bench.sorter_with(Timing {
        own: Duration::from_hours(1),
        ..NOW
    });
    rounds(&mut sorter).await;
    assert_eq!(bench.reported(42), []);
    bench.fake(|fake| {
        fake.open.clear();
        fake.orders.insert(42, Some("delivered"));
    });
    let mut sorter = bench.sorter();
    rounds(&mut sorter).await;
    assert_eq!(bench.album(42), ALL);
}

#[tokio::test]
async fn wrong_files_of_the_admin_stay_where_they_are() {
    for restart in [false, true] {
        let bench = Bench::new().await;
        bench.fake(|fake| fake.open.push(42));
        bench.own(42, "Something else");
        let mut sorter = bench.sorter();
        if restart {
            bench.fake(|fake| fake.lose.push("rejected"));
            round(&mut sorter).await;
            round(&mut sorter).await;
            sorter = bench.sorter();
        }
        rounds(&mut sorter).await;
        let rejected = ("rejected".to_owned(), "wrong_album".to_owned());
        assert_eq!(bench.reported(42).last(), Some(&rejected));
        assert_eq!(names(&bench.dir.join("incoming/42")).len(), 5);
        // Taken away again: the order is free.
        fs::remove_dir_all(bench.dir.join("incoming/42")).unwrap();
        let mut sorter = bench.sorter_with(Timing {
            missing: Duration::ZERO,
            ..NOW
        });
        rounds(&mut sorter).await;
        assert_eq!(bench.statuses(42).last().unwrap(), "returned");
        assert_eq!(names(&bench.dir.join("incoming/.starr-returned")), [""; 0]);
    }
}

/// What an adapter brings after the admin's files is the adapter's.
#[tokio::test]
async fn a_delivery_after_files_of_the_admin_can_go_back() {
    let bench = Bench::new().await;
    fs::write(bench.dir.join("incoming/.starr-returned/own-42"), "").unwrap();
    bench.own(42, "Something else");
    bench.deliver(42, []);
    let mut sorter = bench.sorter();
    rounds(&mut sorter).await;
    assert_eq!(bench.statuses(42).last().unwrap(), "returned");
}

/// As when `MusicBrainz` does not answer for one album.
#[tokio::test]
async fn an_album_starr_cannot_describe_keeps_no_other() {
    let bench = Bench::new().await;
    bench.deliver(42, 1..=4);
    bench.deliver(43, 1..=4);
    bench.fake(|fake| fake.unknown.push(42));
    let mut sorter = bench.sorter();
    rounds(&mut sorter).await;
    assert_eq!(bench.statuses(43), ["sorting", "sorted"]);
    assert_eq!(bench.statuses(42), [""; 0]);
    let last = bench.fake(|fake| fake.hellos.last().cloned().unwrap());
    assert_eq!(last["state"], "attention");
    assert!(last["message"].as_str().unwrap().contains("order 42"));
}

#[tokio::test]
async fn emptied_folders_go_too() {
    let bench = Bench::new().await;
    for at in 1..=4 {
        bench.put(&format!("42/CD1/0{at} - Tone {at}x.flac"), &tone());
    }
    bench.put("42/CD1/Thumbs.db", b"");
    bench.deliver(42, []);
    let mut sorter = bench.sorter();
    rounds(&mut sorter).await;
    assert_eq!(bench.album(42), ALL);
    assert!(!bench.is_there("incoming/42"));
}

#[tokio::test]
async fn an_incoming_folder_that_is_not_mounted_is_no_fault_of_an_order() {
    let bench = Bench::new().await;
    fs::remove_dir(bench.dir.join("incoming/.starr-returned")).unwrap();
    bench.fake(|fake| fake.orders.insert(42, Some("delivered")));
    let mut sorter = bench.sorter_with(Timing {
        missing: Duration::ZERO,
        ..NOW
    });
    rounds(&mut sorter).await;
    assert_eq!(bench.statuses(42), [""; 0]);
    let last = bench.fake(|fake| fake.hellos.last().cloned().unwrap());
    assert!(last["message"].as_str().unwrap().contains("not mounted"));
}

/// The music folder is gone: the admin hears it, no order is at fault.
#[tokio::test]
async fn a_missing_mount_needs_attention_and_changes_no_order() {
    let bench = Bench::new().await;
    let mark = bench.dir.join("music/.starr-sort");
    fs::remove_dir_all(&mark).unwrap();
    bench.deliver(42, 1..=4);
    bench.deliver(43, 1..=4);
    let mut sorter = bench.sorter();
    rounds(&mut sorter).await;
    let last = bench.fake(|fake| fake.hellos.last().cloned().unwrap());
    assert_eq!(last["state"], "attention");
    assert!(last["message"].as_str().unwrap().contains("not mounted"));
    assert_eq!(names(&bench.dir.join("music")), [""; 0]);
    for order in [42, 43] {
        assert!(!bench.statuses(order).contains(&"rejected".to_owned()));
        assert!(bench.is_there(&format!("incoming/{order}/.done")));
    }
}

#[tokio::test]
async fn among_thousands_of_folders_only_those_of_orders_are_touched() {
    let bench = Bench::new().await;
    for at in 0..3_000 {
        fs::create_dir(bench.dir.join(format!("incoming/Album {at}"))).unwrap();
    }
    bench.put("042/.done", b"");
    bench.put("77/.done", b"");
    bench.deliver(42, 1..=4);
    let mut sorter = bench.sorter();
    rounds(&mut sorter).await;
    assert_eq!(bench.album(42), ALL);
    // One more: the sorter's own.
    assert_eq!(names(&bench.dir.join("incoming")).len(), 3_003);
    assert!(bench.is_there("incoming/042/.done") && bench.is_there("incoming/77/.done"));
}

#[tokio::test]
async fn a_set_up_that_cannot_work_ends_the_sorter() {
    let stop = |change: fn(&mut Fake)| async move {
        let bench = Bench::new().await;
        bench.fake(change);
        let result = bench.sorter().round(&CancellationToken::new()).await;
        result.unwrap_err()
    };
    assert!(matches!(stop(|f| f.role = Some("adapter")).await, Stop::Role(name) if name == "Mine"));
    assert!(matches!(
        stop(|f| f.version = Some(3)).await,
        Stop::Version(3)
    ));
    let unknown = |f: &mut Fake| f.instead = Some(ResponseTemplate::new(404));
    assert!(matches!(stop(unknown).await, Stop::NoInterface));
    let refused = |f: &mut Fake| f.instead = Some(ResponseTemplate::new(401));
    assert!(matches!(stop(refused).await, Stop::Key));
}

// The process itself.

/// A running `starr sort` whose lines arrive on a channel.
struct Process {
    child: Child,
    lines: mpsc::Receiver<String>,
}

impl Process {
    fn start(command: &mut Command) -> Self {
        let mut child = command.spawn().unwrap();
        let (tx, lines) = mpsc::channel();
        let out = child.stdout.take().unwrap();
        std::thread::spawn(move || {
            for line in BufReader::new(out).lines().map_while(Result::ok) {
                let _ = tx.send(line);
            }
        });
        Self { child, lines }
    }

    fn wait_for(&self, needle: &str) {
        let mut seen = Vec::new();
        while let Ok(line) = self.lines.recv_timeout(Duration::from_secs(20)) {
            if line.contains(needle) {
                return;
            }
            seen.push(line);
        }
        panic!("no line with `{needle}`:\n{}", seen.join("\n"));
    }

    fn terminate(&self) {
        let id = self.child.id().to_string();
        let sent = Command::new("kill").args(["-TERM", &id]).status().unwrap();
        assert!(sent.success());
    }
}

impl Drop for Process {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn end(command: &mut Command) -> (Option<i32>, String) {
    let Output {
        status,
        stdout,
        stderr,
    } = command.output().unwrap();
    let text = [stdout, stderr].concat();
    (status.code(), String::from_utf8(text).unwrap())
}

#[tokio::test(flavor = "multi_thread")]
async fn a_wrong_set_up_is_named_with_its_exit_code() {
    let bench = Bench::new().await;
    let ends = |command: &mut Command, code, needle: &str| {
        let (found, text) = end(command);
        assert_eq!(found, Some(code), "{text}");
        assert!(text.contains(needle), "{text}");
        assert!(!text.contains(KEY), "{text}");
    };
    let command = || bench.command(&[]);
    let music = bench.dir.join("music");

    ends(
        command().env_remove("STARR_SORT_URL"),
        2,
        "STARR_SORT_URL is not set",
    );
    ends(command().env("STARR_SORT_KEY", ""), 2, "STARR_SORT_KEY");
    ends(command().env("STARR_SORT_KEY_FILE", "/x"), 2, "not both");
    let no_file = bench.dir.join("no-key");
    let mut from_file = command();
    from_file
        .env_remove("STARR_SORT_KEY")
        .env("STARR_SORT_KEY_FILE", &no_file);
    ends(&mut from_file, 2, "key file");
    fs::write(&no_file, "another-key\n").unwrap();
    ends(&mut from_file, 3, "does not accept the key");
    bench.fake(|fake| fake.role = Some("adapter"));
    ends(&mut command(), 3, "is no sorter");
    bench.fake(|fake| fake.role = None);

    ends(
        command().env("STARR_SORT_MUSIC", bench.dir.join("none")),
        4,
        "Is it mounted?",
    );
    ends(
        command().env("STARR_SORT_BIN", &music),
        4,
        "inside each other",
    );
    fs::set_permissions(&music, fs::Permissions::from_mode(0o555)).unwrap();
    // Root may write anywhere.
    if fs::write(music.join("x"), "").is_err() {
        ends(&mut command(), 4, "cannot write there");
    }
    fs::set_permissions(&music, fs::Permissions::from_mode(0o755)).unwrap();
    fs::remove_dir_all(music.join(".starr-sort")).unwrap();
    ends(&mut command(), 4, "starr sort --set-up");

    ends(&mut bench.command(&["--set-up"]), 0, "are set up");
    bench.fake(|fake| fake.version = Some(3));
    ends(&mut command(), 5, "version 3");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_process_sorts_for_others_to_read_and_stops_when_asked() {
    let bench = Bench::new().await;
    bench.deliver(42, 1..=4);
    let healthy = || end(&mut bench.command(&["--healthcheck"])).0 == Some(0);
    assert!(!healthy());

    // A shell whose umask keeps everything to itself.
    let mut command = Command::new("/bin/sh");
    let sort = bench.command(&[]);
    command
        .args(["-c", "umask 077; exec \"$0\" sort", STARR])
        .env_clear()
        .envs(
            sort.get_envs()
                .filter_map(|(name, value)| Some((name, value?))),
        )
        .stdout(Stdio::piped());
    let mut first = Process::start(&mut command);
    first.wait_for("sorter started");
    assert!(healthy());
    let second = Process::start(&mut bench.command(&[]));
    second.wait_for("another sorter uses this folder");

    let until = Instant::now() + Duration::from_secs(60);
    while bench.statuses(42) != ["sorting", "sorted"] {
        assert!(Instant::now() < until, "{:?}", bench.reported(42));
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert_eq!(bench.album(42), ALL);
    let mode = |path: &str| {
        let found = fs::metadata(bench.dir.join("music/Nobody").join(path)).unwrap();
        found.permissions().mode() & 0o777
    };
    assert_eq!(mode("Tones 42 (2020)"), 0o755);
    assert_eq!(mode("Tones 42 (2020)/01 - Tone 1x.flac"), 0o644);

    first.terminate();
    first.wait_for("sorter stopped");
    assert_eq!(first.child.wait().unwrap().code(), Some(0));
}
