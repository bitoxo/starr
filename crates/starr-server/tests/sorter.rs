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
    missing: Duration::from_hours(1),
    whole_list: Duration::from_hours(12),
    details: Duration::ZERO,
    idle: Duration::ZERO,
    call: Duration::from_hours(1),
};

/// What the fake knows and was told.
type AtSorting = Box<dyn FnOnce(&mut Fake) -> Option<ResponseTemplate> + Send>;

type AtOpen = Box<dyn FnOnce(&mut Fake) + Send>;

#[derive(Default)]
struct Fake {
    /// Orders of the sorter: their status, and how many tracks there are.
    orders: BTreeMap<i64, Option<&'static str>>,
    hellos: Vec<Value>,
    /// Order and body.
    reports: Vec<(i64, Value)>,
    /// Orders the sorter may take although nobody delivered them.
    open: Vec<i64>,
    /// Orders an adapter left behind; `None`: an earlier Starr.
    abandoned: Option<Vec<i64>>,
    /// What happens when the sorter asks for them after so many other times.
    at_open: Option<(usize, AtOpen)>,
    /// Orders whose editions cannot be read.
    unknown: Vec<i64>,
    /// Statuses a report of which is lost: Starr goes away before it.
    lose: Vec<&'static str>,
    /// Statuses a report of which is taken, but its answer is lost.
    deaf: Vec<&'static str>,
    /// Statuses a report of which is answered "withdrawn".
    withdraw: Vec<&'static str>,
    /// The next `sorted` comes when the same files were delivered anew.
    anew: bool,
    /// Statuses a report of which is refused.
    refuse: Vec<&'static str>,
    /// A Starr from before reports had an `album`.
    no_album: bool,
    /// One from before they said what was decided and what had come.
    no_decisions: bool,
    /// `paused`: the sorter is. `no_holds`: a Starr from before a report said
    /// what can be taken back.
    special: Vec<&'static str>,
    /// What admins took back, and what was said to come of it.
    corrections: Vec<Value>,
    corrected: Vec<(String, Value)>,
    editions: Vec<Value>,
    /// What the details of an order say besides.
    brief: BTreeMap<&'static str, Value>,
    /// What else an order says.
    extra: BTreeMap<&'static str, Value>,
    /// How long the catalog says the last track is.
    length: Option<u32>,
    /// Why what was delivered before was not right.
    again: Option<&'static str>,
    /// One answer instead of the next one.
    instead: Option<ResponseTemplate>,
    /// Whether `incoming/<id>` was there at each `returned`.
    there_at_return: Vec<bool>,
    /// Orders the sorter got since it last asked for the new ones.
    fresh: Vec<i64>,
    /// The number of every delivery, and the admin's answer about it.
    delivery: i64,
    decision: Option<Value>,
    /// The answer comes when the sorter asks for the cover: in the middle of
    /// its work.
    decide_late: Option<Value>,
    /// Reports of `sorting` until one is answered "withdrawn".
    withdraw_after: Option<usize>,
    /// What happens at the report of `sorting` after so many others, and an
    /// answer other than the usual one.
    at_sorting: Option<(usize, AtSorting)>,
    /// How many covers were asked for, and the answer to each.
    covers: usize,
    /// A file somebody puts there when the sorter asks for the cover.
    add_at_cover: Option<PathBuf>,
    cover: Option<ResponseTemplate>,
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

fn order_json(id: i64, status: Option<&str>, fake: &Fake) -> Value {
    let mut order = json!({
        "delivery": fake.delivery, "decision": fake.decision,
        "id": id, "releaseGroup": album_id(id), "artist": "Nobody", "title": format!("Tones {id}"),
        "primaryType": "album", "secondaryTypes": [], "releaseDate": "2020-02-01",
        "releaseDatePrecision": "month", "released": true, "tracks": TRACKS, "tracksOnServer": 0,
        "quality": "best", "status": status, "again": null,
    });
    for (name, value) in &fake.extra {
        order[*name] = value.clone();
    }
    order
}

fn details_json(id: i64, status: Option<&str>, version: u32, fake: &Fake) -> Value {
    let base = u128::try_from(id).unwrap() * 100;
    let track = |at: u32| {
        json!({
            "id": Uuid::from_u128(base + u128::from(at)),
            "recording": Uuid::from_u128(base + 50 + u128::from(at)),
            "position": at, "title": format!("Tone {at}x"), "lengthMs": fake.length.filter(|_| at == TRACKS), "artists": [],
        })
    };
    let mut order = order_json(id, status, fake);
    order["again"] = fake
        .again
        .map_or(Value::Null, |why| json!({ "reason": why, "message": null }));
    json!({
        "version": version, "order": order,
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

impl Fake {
    /// What a test wants to happen now, at a report of `sorting`.
    fn at_last(&mut self) -> Option<ResponseTemplate> {
        let (left, then) = self.at_sorting.take()?;
        if left == 0 {
            return then(self);
        }
        self.at_sorting = Some((left - 1, then));
        None
    }

    fn folders(&mut self, version: u32) -> ResponseTemplate {
        match self.at_open.take() {
            Some((0, then)) => then(self),
            Some((left, then)) => self.at_open = Some((left - 1, then)),
            None => {}
        }
        if let Some(answer) = self.instead.take() {
            return answer;
        }
        let mut answer = json!({ "version": version, "ids": self.open });
        if let Some(abandoned) = &self.abandoned {
            answer["abandoned"] = json!(abandoned);
        }
        ResponseTemplate::new(200).set_body_json(answer)
    }

    fn cover(&mut self, id: i64) -> ResponseTemplate {
        self.covers += 1;
        if let Some(path) = self.add_at_cover.take() {
            fs::write(path, tone()).unwrap();
        }
        if let Some(decision) = self.decide_late.take() {
            self.decision = Some(decision);
            self.fresh.push(id);
            self.orders.insert(id, Some("sorting"));
        }
        self.cover.clone().unwrap_or(ResponseTemplate::new(404))
    }

    fn page(&mut self, version: u32, since: bool) -> ResponseTemplate {
        let fresh = std::mem::take(&mut self.fresh);
        let orders = self.orders.iter();
        let orders = orders.filter(|(id, _)| !since || fresh.contains(id));
        let orders: Vec<_> = orders
            .map(|(id, status)| order_json(*id, *status, self))
            .collect();
        let mut page = json!({ "version": version, "orders": orders, "next": "1", "more": false });
        if !self.corrections.is_empty() {
            page["corrections"] = json!(self.corrections);
        }
        if !self.editions.is_empty() {
            page["otherEditions"] = json!(self.editions);
        }
        ResponseTemplate::new(200).set_body_json(page)
    }

    /// What the sorter reads for a look or a choice.
    fn album_of_task(&self, version: u32) -> ResponseTemplate {
        if self.special.contains(&"no_editions_now") {
            return ResponseTemplate::new(503);
        }
        self.details(42, None, version)
    }

    fn details(&self, id: i64, status: Option<&str>, version: u32) -> ResponseTemplate {
        let mut details = details_json(id, status, version, self);
        for (name, value) in &self.brief {
            details[*name] = value.clone();
        }
        ResponseTemplate::new(200).set_body_json(details)
    }

    /// The sorter says what came of correction `id`.
    fn closed(&mut self, id: &str, body: Value) -> ResponseTemplate {
        let knows_same = !self.special.contains(&"no_same");
        if !knows_same && body["holds"]["bin"].get("same").is_some() {
            return ResponseTemplate::new(422);
        }
        self.corrections.retain(|open| open["id"] != id);
        self.editions.retain(|open| open["id"] != id);
        self.corrected.push((id.to_owned(), body));
        if let Some(at) = self.deaf.iter().position(|lost| *lost == "corrected") {
            self.deaf.remove(at);
            return ResponseTemplate::new(502);
        }
        ResponseTemplate::new(200).set_body_json(json!({ "taken": true }))
    }

    fn taken(&self, reported: &str) -> Value {
        let mut taken = json!({ "order": "open" });
        if let Some(old) = self.brief.get("oldFiles").filter(|_| reported == "sorting") {
            taken["oldFiles"] = old.clone();
        }
        taken
    }

    /// Whether a report comes too late, or a test wants it to.
    fn withdraws(&mut self, id: i64, reported: &str, body: &Value) -> bool {
        if self.withdraw.contains(&reported) {
            self.orders.remove(&id);
            return true;
        }
        if reported == "sorted" && std::mem::take(&mut self.anew) {
            self.delivery += 1;
            self.orders.insert(id, Some("delivered"));
            self.fresh.push(id);
            return true;
        }
        let decision = self.decision.as_ref().map(|decision| &decision["id"]);
        let knows = reported == "sorted" || body.get("decision") == decision;
        let begins = reported == "sorting" && body.get("delivery").is_none();
        if !begins && (body["delivery"] != self.delivery || !knows) {
            return true;
        }
        if reported == "sorting"
            && let Some(left) = &mut self.withdraw_after
        {
            if *left == 0 {
                self.orders.remove(&id);
                return true;
            }
            *left -= 1;
        }
        false
    }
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
                json!({ "version": version, "name": "Mine", "role": role, "paused": fake.special.contains(&"paused") }),
            );
        }
        if path == "wanted" {
            return fake.page(version, request.url.query().is_some());
        }
        if path == "open" {
            return fake.folders(version);
        }
        if let Some(id) = path.strip_prefix("corrections/") {
            return match request.method.as_str() {
                "GET" => fake.album_of_task(version),
                _ => fake.closed(id, body),
            };
        }
        let mut parts = path.split('/').skip(1);
        let id: i64 = parts.next().unwrap().parse().unwrap();
        if body["status"] == "sorting" && fake.open.contains(&id) {
            fake.open.retain(|open| *open != id);
            fake.orders.insert(id, None);
            fake.fresh.push(id);
        }
        let Some(&status) = fake.orders.get(&id) else {
            return ResponseTemplate::new(404);
        };
        let what = parts.next();
        if what == Some("cover") {
            return fake.cover(id);
        }
        if what.is_none() {
            if fake.unknown.contains(&id) {
                return ResponseTemplate::new(503);
            }
            return fake.details(id, status, version);
        }
        let reported = body["status"].as_str().unwrap().to_owned();
        if reported == "sorting"
            && let Some(answer) = fake.at_last()
        {
            return answer;
        }
        if let Some(at) = fake.lose.iter().position(|lost| *lost == reported) {
            fake.lose.remove(at);
            return ResponseTemplate::new(502);
        }
        if fake.refuse.contains(&reported.as_str())
            || (fake.no_album || fake.no_decisions || fake.special.contains(&"no_holds"))
                && body.get("holds").is_some()
            || fake.no_album && body.get("album").is_some()
            || (fake.no_album || fake.no_decisions)
                && (body.get("decisions").is_some() || body.get("delivered").is_some())
        {
            return ResponseTemplate::new(422);
        }
        if fake.withdraws(id, &reported, &body) {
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
        ok(fake.taken(&reported))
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

    fn mark(&self, order: impl std::fmt::Display) {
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
    // Nothing stays behind but what can be taken back.
    assert_eq!(
        names(&bench.dir.join("music/.starr-sort")),
        ["albums", "lock"]
    );
    let hellos = bench.fake(|fake| fake.hellos.clone());
    let version = starr_core::VERSION;
    let ready = json!({ "version": version, "state": "ready" });
    assert!(!hellos.is_empty() && hellos.iter().all(|hello| *hello == ready));
}

/// Starr says after minutes without a call that the sorter is off; a large
/// album on a slow disk takes longer.
#[tokio::test]
async fn it_goes_on_calling_while_it_works() {
    let bench = Bench::new().await;
    bench.deliver(42, 1..=4);
    let mut sorter = bench.sorter_with(Timing {
        call: Duration::from_millis(100),
        ..NOW
    });
    rounds(&mut sorter).await;
    assert_eq!(bench.statuses(42), ["sorting", "sorted"]);
    let calls = bench.server.received_requests().await.unwrap();
    let calls = calls.iter().map(|call| call.url.path().to_owned());
    let calls: Vec<_> = calls.collect();
    let begun = calls.iter().position(|call| call.ends_with("/status"));
    let done = calls.iter().rposition(|call| call.ends_with("/status"));
    let between = &calls[begun.unwrap()..done.unwrap()];
    assert!(
        between
            .iter()
            .any(|call| call.ends_with("/acquisition/open")),
        "{calls:?}"
    );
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

/// The admin starts the album over during the work, and the adapter hands over
/// the folder it still has: nobody would find files in there.
#[tokio::test]
async fn an_order_delivered_anew_during_the_work_gets_its_answer() {
    let bench = Bench::new().await;
    bench.deliver(42, 1..=4);
    bench.fake(|fake| fake.anew = true);
    let mut sorter = bench.sorter();
    rounds(&mut sorter).await;
    rounds(&mut sorter).await;
    assert_eq!(bench.album(42), ALL);
    assert_eq!(bench.statuses(42).last().unwrap(), "sorted");
    assert!(!bench.is_there("incoming/42"));
}

/// Nobody asks for an album any more, so no order tells the admin.
#[tokio::test]
async fn unfinished_work_that_cannot_be_looked_at_is_told() {
    let bench = Bench::new().await;
    let run = bench
        .dir
        .join(format!("music/.starr-sort/{}", Uuid::new_v4()));
    fs::create_dir(&run).unwrap();
    fs::create_dir(run.join("journal.json")).unwrap();
    let mut sorter = bench.sorter();
    rounds(&mut sorter).await;
    let hello = bench.fake(|fake| fake.hellos.last().cloned()).unwrap();
    assert!(hello.to_string().contains("unfinished work"), "{hello}");
}

#[tokio::test]
async fn another_album_goes_back_after_its_folder_is_out_of_the_way() {
    for restart in [false, true] {
        let bench = Bench::new().await;
        for at in 1..=4 {
            bench.put(&format!("42/0{at} - {}.flac", other(at)), &tone());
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
        // Why is not forgotten because Starr was away.
        let kinds = if restart { vec![] } else { vec!["wrong_album"] };
        assert_eq!(decided(&bench), kinds);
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
    let mut sorter = bench.sorter();
    in_the_way(&bench, &mut sorter).await;
    rounds(&mut sorter).await;
    let reported = bench.reported(42);
    assert_eq!(reported.len(), 2, "{reported:?}");
    assert_eq!(reported[1].0, "unclear");
    assert_eq!(bench.album(42), ["Old.flac"]);

    fs::remove_file(bench.dir.join("music/Nobody/Tones 42 (2020)/Old.flac")).unwrap();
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
    assert_eq!(message, "3 of 4 tracks. Missing: 4 Tone 4x");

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
    assert_eq!(names(&bench.dir.join("music/.starr-sort")).len(), 3);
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

/// What a delivery is made of when it is another album.
const OTHER: &str = "Something else";

/// The title of one of its tracks.
fn other(at: usize) -> String {
    let more = ["", " Entirely", " Again", " Then"][at - 1];
    format!("{OTHER} {at}x{more}")
}

impl Bench {
    /// Files called after `name`, and the mark; `folder` below incoming.
    fn bring(&self, folder: &str, name: &str) {
        for at in 1..=4 {
            let title = match name {
                OTHER => other(at),
                name => format!("{name} {at}x"),
            };
            self.put(&format!("{folder}/0{at} - {title}.flac"), &tone());
        }
        // Another mark, as after a while.
        let mark = self.dir.join("incoming").join(folder).join(".done");
        let _ = fs::remove_file(&mark);
        std::thread::sleep(Duration::from_millis(2));
        self.mark(folder);
    }

    /// The names in a folder below incoming.
    fn lie(&self, folder: &str) -> Vec<String> {
        names(&self.dir.join("incoming").join(folder))
    }

    fn last(&self, order: i64) -> (String, String) {
        self.reported(order).pop().unwrap()
    }

    fn last_hello(&self) -> Value {
        self.fake(|fake| fake.hellos.last().cloned().unwrap())
    }
}

fn is(status: &str, code: &str) -> (String, String) {
    (status.to_owned(), code.to_owned())
}

#[tokio::test]
async fn files_of_the_admin_are_taken_for_an_order_that_is_open() {
    let bench = Bench::new().await;
    bench.fake(|fake| fake.open = vec![42, 44, 45]);
    bench.bring("own/42", "Tone");
    // Not open: an adapter loads it, or nobody wants it.
    bench.bring("own/43", "Tone");
    // Not finished.
    bench.put("own/44/01 - Tone 1x.flac", &tone());
    // The place of adapters, and none reported it.
    bench.bring("45", "Tone");
    let mut sorter = bench.sorter();
    rounds(&mut sorter).await;
    assert_eq!(bench.album(42), ALL);
    assert_eq!(bench.statuses(42), ["sorting", "sorted"]);
    assert_eq!(bench.lie("own"), ["43", "44"]);
    assert_eq!(bench.lie("own/43").len(), 5);
    assert_eq!(bench.lie("own/44").len(), 1);
    assert_eq!(bench.lie("45").len(), 5);
    for order in [43, 44, 45] {
        assert_eq!(bench.reported(order), [], "{order}");
    }
}

#[tokio::test]
async fn wrong_files_of_the_admin_stay_where_they_are() {
    for restart in [false, true] {
        let bench = Bench::new().await;
        bench.fake(|fake| fake.open.push(42));
        bench.bring("own/42", OTHER);
        let mut sorter = bench.sorter();
        if restart {
            bench.fake(|fake| fake.lose.push("rejected"));
            round(&mut sorter).await;
            round(&mut sorter).await;
            sorter = bench.sorter();
        }
        rounds(&mut sorter).await;
        assert_eq!(bench.last(42), is("rejected", "wrong_album"));
        assert_eq!(bench.lie("own/42").len(), 5);
        assert_eq!(bench.lie(".starr-returned"), [""; 0]);
        // Nothing says what they are instead.
        let text = bench.fake(|fake| fake.reports.last().unwrap().1["message"].clone());
        assert!(!text.as_str().unwrap().contains('?'), "{text}");
        // The right ones instead.
        fs::remove_dir_all(bench.dir.join("incoming/own/42")).unwrap();
        bench.bring("own/42", "Tone");
        rounds(&mut sorter).await;
        assert_eq!(bench.album(42), ALL);
        assert!(!bench.is_there("incoming/own/42"));
    }
}

#[tokio::test]
async fn an_album_whose_files_the_admin_took_away_is_free_again() {
    let bench = Bench::new().await;
    bench.fake(|fake| fake.open.push(42));
    bench.bring("own/42", OTHER);
    let mut sorter = bench.sorter_with(Timing {
        missing: Duration::from_millis(50),
        ..NOW
    });
    rounds(&mut sorter).await;
    assert_eq!(bench.last(42), is("rejected", "wrong_album"));
    fs::remove_dir_all(bench.dir.join("incoming/own/42")).unwrap();
    rounds(&mut sorter).await;
    tokio::time::sleep(Duration::from_millis(60)).await;
    rounds(&mut sorter).await;
    assert_eq!(bench.last(42), is("returned", "incomplete"));
    // What an adapter brought and the admin sorted by hand is not.
    bench.bring("43", OTHER);
    bench.fake(|fake| fake.orders.insert(43, Some("unclear")));
    rounds(&mut bench.sorter()).await;
    let mut sorter = bench.sorter_with(Timing {
        missing: Duration::ZERO,
        ..NOW
    });
    rounds(&mut sorter).await;
    fs::remove_dir_all(bench.dir.join("incoming/43")).unwrap();
    rounds(&mut sorter).await;
    assert_eq!(bench.last(43), is("rejected", "wrong_album"));
}

/// The adapter works in its own folder whatever the admin does.
#[tokio::test]
async fn files_of_the_admin_come_before_those_of_an_adapter() {
    let bench = Bench::new().await;
    bench.bring("own/42", "Tone");
    bench.bring("42", OTHER);
    bench.fake(|fake| fake.orders.insert(42, Some("delivered")));
    rounds(&mut bench.sorter()).await;
    assert_eq!(bench.album(42), ALL);
    assert_eq!(bench.lie("42").len(), 5);
    assert_eq!(bench.lie("own"), [""; 0]);

    // The other way round, neither is lost.
    let bench = Bench::new().await;
    bench.bring("own/42", OTHER);
    bench.bring("42", "Tone");
    bench.fake(|fake| fake.orders.insert(42, Some("delivered")));
    rounds(&mut bench.sorter()).await;
    assert_eq!(bench.last(42), is("rejected", "wrong_album"));
    assert_eq!((bench.lie("42").len(), bench.lie("own/42").len()), (5, 5));
}

/// The admin changes what an adapter brought, in its folder, and marks it
/// anew: it is no longer what the adapter can be blamed for.
#[tokio::test]
async fn what_the_admin_marked_anew_is_never_set_aside() {
    for status in ["unclear", "rejected", "sorting"] {
        let bench = Bench::new().await;
        bench.bring("42", OTHER);
        bench.fake(|fake| fake.orders.insert(42, Some(status)));
        let mut sorter = bench.sorter();
        rounds(&mut sorter).await;
        assert_eq!(bench.last(42), is("rejected", "wrong_album"), "{status}");
        assert_eq!(bench.lie("42").len(), 5);
        let text = bench.fake(|fake| fake.reports.last().unwrap().1["message"].clone());
        assert!(text.as_str().unwrap().contains("incoming/42"), "{text}");
        bench.bring("42", OTHER);
        rounds(&mut sorter).await;
        assert_eq!(bench.lie("42").len(), 5);
        // The adapter delivers anew: now it goes back.
        bench.bring("42", OTHER);
        bench.fake(|fake| fake.orders.insert(42, Some("delivered")));
        rounds(&mut bench.sorter()).await;
        assert_eq!(bench.last(42), is("returned", "wrong_album"));
        assert!(!bench.is_there("incoming/42"));
    }
}

/// The mark is still the adapter's while the admin replaces the files.
#[tokio::test]
async fn files_the_admin_is_changing_are_never_set_aside() {
    for marked in [false, true] {
        let bench = Bench::new().await;
        bench.bring("42", "Tone");
        bench.old_music();
        bench.fake(|fake| fake.orders.insert(42, Some("delivered")));
        let mut sorter = bench.sorter_with(Timing {
            whole_list: Duration::ZERO,
            ..NOW
        });
        rounds(&mut sorter).await;
        assert_eq!(bench.last(42).0, "unclear");
        for at in 1..=4 {
            let old = format!("incoming/42/0{at} - Tone {at}x.flac");
            fs::remove_file(bench.dir.join(old)).unwrap();
        }
        if marked {
            bench.bring("42", OTHER);
        } else {
            bench.put("42/01 - Something else 1x.flac", &tone());
        }
        rounds(&mut sorter).await;
        assert_eq!(bench.last(42), is("rejected", "wrong_album"));
        assert!(bench.is_there("incoming/42/01 - Something else 1x.flac"));
    }
}

/// Starr lists an order the sorter took as a new one of its.
#[tokio::test]
async fn an_order_taken_for_the_admin_is_tried_once() {
    let bench = Bench::new().await;
    bench.fake(|fake| fake.open.push(42));
    bench.bring("own/42", OTHER);
    let mut sorter = bench.sorter();
    rounds(&mut sorter).await;
    rounds(&mut sorter).await;
    assert_eq!(bench.statuses(42), ["sorting", "rejected"]);
}

#[tokio::test]
async fn a_folder_of_the_admin_that_cannot_be_opened_is_named() {
    let bench = Bench::new().await;
    bench.fake(|fake| fake.open.push(42));
    bench.bring("own/42", "Tone");
    let folder = bench.dir.join("incoming/own/42");
    fs::set_permissions(&folder, fs::Permissions::from_mode(0o000)).unwrap();
    // Root may look anywhere.
    let closed = fs::read_dir(&folder).is_err();
    rounds(&mut bench.sorter()).await;
    fs::set_permissions(&folder, fs::Permissions::from_mode(0o755)).unwrap();
    if closed {
        let last = bench.last_hello();
        assert_eq!(last["state"], "attention");
        let text = last["message"].as_str().unwrap();
        assert!(text.contains("incoming/own/42"), "{text}");
    }
}

/// "Wrong album" gives it back to the adapter, and the old folder is still
/// there with its mark.
#[tokio::test]
async fn an_order_that_was_started_over_is_not_taken_back() {
    let bench = Bench::new().await;
    bench.bring("42", "Tone");
    bench.old_music();
    bench.fake(|fake| fake.orders.insert(42, Some("delivered")));
    let mut sorter = bench.sorter();
    rounds(&mut sorter).await;
    assert_eq!(bench.statuses(42), ["sorting", "unclear"]);
    bench.fake(|fake| {
        fake.orders.remove(&42);
        fake.open.push(42);
    });
    rounds(&mut sorter).await;
    rounds(&mut bench.sorter()).await;
    assert_eq!(bench.statuses(42), ["sorting", "unclear"]);
    assert_eq!(bench.lie("42").len(), 5);
}

/// While the old files are sorted, the order is started over and delivered
/// anew: neither outcome is about the new files.
#[tokio::test(flavor = "multi_thread")]
async fn an_outcome_never_counts_for_a_delivery_that_came_meanwhile() {
    for old in [OTHER, "Tone"] {
        let bench = Bench::new().await;
        bench.bring("42", old);
        bench.fake(|fake| fake.orders.insert(42, Some("delivered")));
        let mut sorter = bench.sorter();
        round(&mut sorter).await;
        let meanwhile = async {
            while bench.statuses(42).is_empty() {
                tokio::time::sleep(Duration::from_millis(1)).await;
            }
            bench.put("42/new.txt", b"");
            fs::remove_file(bench.dir.join("incoming/42/.done")).unwrap();
            bench.mark(42);
            bench.fake(|fake| fake.orders.insert(42, Some("delivered")));
        };
        tokio::join!(round(&mut sorter), meanwhile);
        assert_eq!(bench.statuses(42), ["sorting"], "{old}");
        assert!(bench.is_there("incoming/42/new.txt"));
        assert_eq!(bench.lie(".starr-returned"), [""; 0]);
        // It has its turn.
        rounds(&mut sorter).await;
        assert!(bench.statuses(42).len() > 2, "{old}");
    }
}

/// The wrong files were sorted, so they carry the IDs of this album.
#[tokio::test]
async fn right_files_after_wrong_ones_are_not_called_sorted() {
    let bench = Bench::new().await;
    bench.deliver(42, 1..=4);
    rounds(&mut bench.sorter()).await;
    bench.fake(|fake| fake.again = Some("wrong_album"));
    bench.deliver(42, 1..=4);
    let mut sorter = bench.sorter();
    rounds(&mut sorter).await;
    assert_eq!(bench.last(42), is("unclear", "already_there"));
    assert_eq!(bench.lie("42").len(), 5);
    fs::remove_dir_all(bench.dir.join("music/Nobody")).unwrap();
    bench.bring("42", "Tone");
    rounds(&mut sorter).await;
    assert_eq!(bench.last(42), is("sorted", ""));
    assert_eq!(bench.album(42), ALL);
}

fn cover(bytes: Vec<u8>) -> ResponseTemplate {
    ResponseTemplate::new(200)
        .insert_header("content-type", "image/jpeg")
        .set_body_bytes(bytes)
}

/// A delivered one belongs to the files; else Starr's; and an album never
/// waits for one.
#[tokio::test]
async fn a_cover_comes_from_starr_or_not_at_all() {
    let jpeg = |last: u8| [&[0xff, 0xd8, 0xff, 0xe0][..], &[last; 100]].concat();
    for (answer, there) in [
        (cover(jpeg(1)), Some(jpeg(1))),
        (cover(b"<html>".to_vec()), None),
        (cover(vec![0xff; 11 * 1024 * 1024]), None),
        (ResponseTemplate::new(404), None),
        (ResponseTemplate::new(503), None),
    ] {
        let bench = Bench::new().await;
        bench.fake(|fake| fake.cover = Some(answer));
        bench.deliver(42, 1..=4);
        rounds(&mut bench.sorter()).await;
        assert_eq!(bench.statuses(42), ["sorting", "sorted"]);
        assert_eq!(bench.fake(|fake| fake.covers), 1);
        let found = fs::read(bench.dir.join("music/Nobody/Tones 42 (2020)/cover.jpg"));
        assert_eq!(found.ok(), there);
    }
    let bench = Bench::new().await;
    bench.fake(|fake| fake.cover = Some(cover(jpeg(1))));
    bench.put("42/cover.jpg", &jpeg(2));
    bench.deliver(42, 1..=4);
    rounds(&mut bench.sorter()).await;
    let found = fs::read(bench.dir.join("music/Nobody/Tones 42 (2020)/cover.jpg"));
    assert_eq!(found.unwrap(), jpeg(2));
}

/// The album's folder has files that do not say what they are; returns the
/// question.
async fn in_the_way(bench: &Bench, sorter: &mut Sorter) -> Value {
    bench.old_music();
    bench.deliver(42, 1..=4);
    rounds(sorter).await;
    assert_eq!(bench.last(42), is("unclear", "unknown_files"));
    bench.fake(|fake| fake.reports.last().unwrap().1["findings"].clone())
}

/// The admin agrees to `question`.
fn agreed(question: &Value) -> Value {
    json!({ "id": "one", "basis": question["basis"], "edition": null,
            "replace": question["replacement"]["token"] })
}

impl Bench {
    /// Where the album belongs, a file that does not say what it is.
    fn old_music(&self) {
        let old = self.dir.join("music/Nobody/Tones 42 (2020)");
        fs::create_dir_all(&old).unwrap();
        fs::write(old.join("Old.flac"), tone()).unwrap();
    }

    fn decide(&self, decision: Value) {
        self.fake(|fake| {
            fake.decision = Some(decision);
            fake.orders.insert(42, Some("sorting"));
            fake.fresh.push(42);
        });
    }

    fn binned(&self) -> usize {
        let files = Command::new("find")
            .arg(self.dir.join("bin"))
            .args(["-name", "Old.flac"])
            .output()
            .unwrap();
        String::from_utf8(files.stdout).unwrap().lines().count()
    }
}

/// The report of the outcome is lost, once with a restart: old files are
/// replaced once and the outcome is told.
#[tokio::test]
async fn a_replacement_is_done_once_whatever_is_lost() {
    for restart in [false, true] {
        for lost in ["sorting", "sorted"] {
            let bench = Bench::new().await;
            let mut sorter = bench.sorter();
            let question = in_the_way(&bench, &mut sorter).await;
            bench.decide(agreed(&question));
            bench.fake(|fake| fake.lose.push(lost));
            for _ in 0..3 {
                round(&mut sorter).await;
            }
            if restart {
                sorter = bench.sorter();
            }
            rounds(&mut sorter).await;
            assert_eq!(bench.last(42), is("sorted", ""), "{lost}");
            assert_eq!(bench.album(42), ALL);
            assert_eq!(bench.binned(), 1);
            let last = bench.fake(|fake| fake.reports.last().unwrap().1.clone());
            assert_eq!(last["message"], "Old files in the bin: 1");
            assert_eq!(last["decision"], "one");
        }
    }
}

/// Decided otherwise after the sorter read the order: it asks once more
/// before old files go.
#[tokio::test]
async fn nothing_is_replaced_that_starr_does_not_confirm() {
    let bench = Bench::new().await;
    let mut sorter = bench.sorter();
    let question = in_the_way(&bench, &mut sorter).await;
    bench.decide(agreed(&question));
    bench.fake(|fake| {
        let mut other = agreed(&question);
        other["id"] = json!("two");
        other["replace"] = Value::Null;
        fake.decide_late = Some(other);
    });
    rounds(&mut sorter).await;
    assert_eq!(bench.album(42), ["Old.flac"]);
    assert_eq!(bench.binned(), 0);
}

/// Started over before the sort, or while it makes its copies.
#[tokio::test]
async fn an_order_withdrawn_before_the_move_replaces_nothing() {
    for reports in [0, 1] {
        let bench = Bench::new().await;
        let mut sorter = bench.sorter();
        let question = in_the_way(&bench, &mut sorter).await;
        bench.decide(agreed(&question));
        bench.fake(|fake| fake.withdraw_after = Some(reports));
        rounds(&mut sorter).await;
        assert_eq!(bench.album(42), ["Old.flac"]);
        assert_eq!((bench.binned(), bench.lie("42").len()), (0, 5));
        assert_eq!(bench.last_hello()["state"], "ready");
    }
}

/// Starr is away when the copies are made: that is said as it is, and it goes
/// on when Starr is back.
#[tokio::test]
async fn a_silent_starr_before_the_move_is_told_as_such() {
    let bench = Bench::new().await;
    let mut sorter = bench.sorter();
    let question = in_the_way(&bench, &mut sorter).await;
    bench.decide(agreed(&question));
    bench.fake(|fake| {
        fake.at_sorting = Some((1, Box::new(|_| Some(ResponseTemplate::new(502)))));
    });
    rounds(&mut sorter).await;
    assert_eq!(bench.album(42), ["Old.flac"]);
    assert_eq!(bench.binned(), 0);
    let hello = bench.last_hello();
    let text = hello["message"].as_str().unwrap_or_default();
    assert!(text.contains("Starr did not answer"), "{hello}");
    rounds(&mut bench.sorter()).await;
    assert_eq!(bench.last(42), is("sorted", ""));
    assert_eq!(bench.binned(), 1);
}

/// The album is delivered anew while the copies are made, and the list is not
/// told: the sorter finds out by itself.
#[tokio::test]
async fn a_delivery_that_comes_during_the_copies_is_sorted_next() {
    let bench = Bench::new().await;
    let mut sorter = bench.sorter();
    let question = in_the_way(&bench, &mut sorter).await;
    bench.decide(agreed(&question));
    bench.fake(|fake| {
        let anew = |fake: &mut Fake| {
            fake.delivery += 1;
            fake.decision = None;
            fake.orders.insert(42, Some("delivered"));
            Some(ResponseTemplate::new(200).set_body_json(json!({ "order": "withdrawn" })))
        };
        fake.at_sorting = Some((1, Box::new(anew)));
    });
    rounds(&mut sorter).await;
    assert_eq!(bench.album(42), ["Old.flac"]);
    let last = bench.fake(|fake| fake.reports.last().unwrap().1.clone());
    assert_eq!(
        (&last["status"], &last["delivery"]),
        (&json!("unclear"), &json!(1))
    );
}

/// The bin fails at the first move and the order is gone: the same process
/// looks after what is left, not only the next one.
#[tokio::test]
async fn an_interrupted_move_is_looked_after_without_a_restart() {
    use std::os::unix::fs::PermissionsExt;
    let bench = Bench::new().await;
    let mut sorter = bench.sorter();
    let question = in_the_way(&bench, &mut sorter).await;
    bench.decide(agreed(&question));
    let bin = bench.dir.join("bin/starr-bin");
    let mode = |path: &Path, mode| {
        fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
    };
    let there = bin.clone();
    bench.fake(|fake| {
        let fails = move |fake: &mut Fake| {
            mode(&there, 0o555);
            // Started over after the answer.
            fake.orders.remove(&42);
            Some(ResponseTemplate::new(200).set_body_json(json!({ "order": "open" })))
        };
        fake.at_sorting = Some((1, Box::new(fails)));
    });
    let workshop = bench.dir.join("music/.starr-sort");
    for _ in 0..4 {
        round(&mut sorter).await;
        if names(&workshop).len() == 2 {
            break;
        }
    }
    assert_eq!(names(&workshop).len(), 2, "a run is left");
    mode(&bin, 0o755);
    rounds(&mut sorter).await;
    assert_eq!(names(&workshop), ["lock"]);
    assert_eq!(bench.album(42), ["Old.flac"]);
    assert_eq!(bench.binned(), 0);
}

/// A file is added after the sorter has compared the folder with the one the
/// admin chose the edition for.
#[tokio::test]
async fn a_choice_is_not_used_for_files_added_at_the_last_moment() {
    let bench = Bench::new().await;
    // Half of the admin's files are something else.
    for at in [1, 2] {
        bench.put(&format!("own/42/0{at} - Tone {at}x.flac"), &tone());
        bench.put(&format!("own/42/1{at} - {}.flac", other(at)), &tone());
    }
    bench.mark("own/42");
    bench.fake(|fake| fake.open.push(42));
    let mut sorter = bench.sorter();
    rounds(&mut sorter).await;
    let findings = bench.fake(|fake| fake.reports.last().unwrap().1["findings"].clone());
    let edition = findings["candidates"][0]["edition"].clone();
    assert!(edition.is_string(), "{findings}");
    bench.decide(
        json!({ "id": "one", "basis": findings["basis"], "edition": edition,
                         "replace": null }),
    );
    // The list already says `sorting`, so the only word is the cover's.
    let late = bench.dir.join("incoming/own/42/03 - Tone 3x.flac");
    bench.fake(|fake| fake.add_at_cover = Some(late));
    rounds(&mut sorter).await;
    assert_eq!(bench.album(42), [""; 0]);
    let last = bench.fake(|fake| fake.reports.last().unwrap().1.clone());
    assert_eq!(last["status"], "unclear");
    assert_eq!(last["findings"]["changed"], true);
}

/// Its order may be gone, but files can be missing until it is finished.
#[tokio::test]
async fn what_cannot_be_finished_is_told_without_an_order() {
    let bench = Bench::new().await;
    let run = bench
        .dir
        .join("music/.starr-sort")
        .join(Uuid::new_v4().to_string());
    fs::create_dir(&run).unwrap();
    fs::write(run.join("journal.json"), "torn").unwrap();
    rounds(&mut bench.sorter()).await;
    let hello = bench.last_hello();
    assert_eq!(hello["state"], "attention");
    let text = hello["message"].as_str().unwrap();
    assert!(text.starts_with("Cannot finish"), "{text}");
    fs::remove_dir_all(&run).unwrap();
    rounds(&mut bench.sorter()).await;
    assert_eq!(bench.last_hello()["state"], "ready");
}

/// The answer comes while the sorter tries the files again on its own.
#[tokio::test]
async fn an_answer_that_comes_during_a_sort_has_its_turn_next() {
    let bench = Bench::new().await;
    let question = in_the_way(&bench, &mut bench.sorter()).await;
    bench.fake(|fake| fake.decide_late = Some(agreed(&question)));
    // After a restart.
    let mut sorter = bench.sorter();
    rounds(&mut sorter).await;
    rounds(&mut sorter).await;
    assert_eq!(bench.last(42), is("sorted", ""));
    assert_eq!(bench.album(42), ALL);
    assert_eq!(bench.binned(), 1);
}

/// It could not tell one delivery from the other.
#[tokio::test]
async fn an_older_starr_gets_nothing_sorted() {
    let bench = Bench::new().await;
    bench.deliver(42, 1..=4);
    let mut order = bench.fake(|fake| order_json(42, Some("delivered"), fake));
    order.as_object_mut().unwrap().remove("delivery");
    let mut sorter = bench.sorter();
    for _ in 0..3 {
        // The greeting comes only once.
        round(&mut sorter).await;
        let page = json!({ "version": 2, "orders": [order], "next": "1", "more": false });
        bench.fake(|fake| {
            fake.orders.clear();
            fake.instead = Some(ResponseTemplate::new(200).set_body_json(page));
        });
    }
    assert_eq!(bench.statuses(42), [""; 0]);
    assert_eq!(bench.lie("42").len(), 5);
}

/// First the details fail once, then an earlier success must not answer.
#[tokio::test]
async fn an_old_success_is_no_answer_to_files_of_the_admin() {
    let bench = Bench::new().await;
    bench.deliver(42, 1..=3);
    bench.fake(|fake| fake.deaf.push("sorted"));
    rounds(&mut bench.sorter()).await;
    bench.fake(|fake| {
        fake.open.push(42);
        fake.unknown.push(42);
    });
    bench.put("own/42/04 - Tone 4x.flac", &tone());
    bench.mark("own/42");
    rounds(&mut bench.sorter()).await;
    bench.fake(|fake| fake.unknown.clear());
    rounds(&mut bench.sorter()).await;
    assert_eq!(bench.album(42), ALL);
}

#[tokio::test]
async fn a_report_starr_refuses_keeps_no_other_order() {
    for (name, refused) in [("Tone", "sorted"), (OTHER, "returned")] {
        let bench = Bench::new().await;
        for order in ["42", "43"] {
            bench.bring(order, "Tone");
        }
        fs::remove_dir_all(bench.dir.join("incoming/42")).unwrap();
        bench.bring("42", name);
        bench.fake(|fake| {
            fake.orders.insert(42, Some("delivered"));
            fake.orders.insert(43, Some("delivered"));
            fake.refuse.push(refused);
        });
        rounds(&mut bench.sorter()).await;
        assert!(!bench.statuses(43).is_empty(), "{refused}");
        assert_eq!(bench.last_hello()["state"], "attention");
        // Nothing is lost by it.
        assert!(bench.is_there("incoming/42/.done"));
    }
}

/// As on a share that never says the same about a file twice.
#[tokio::test]
async fn files_that_never_come_to_rest_are_told() {
    let bench = Bench::new().await;
    bench.deliver(42, 1..=4);
    let mut sorter = bench.sorter_with(Timing {
        missing: Duration::from_millis(5),
        ..NOW
    });
    for at in 0..4 {
        bench.put("42/log.txt", &vec![b'x'; at]);
        round(&mut sorter).await;
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    let last = bench.last_hello();
    assert_eq!(last["state"], "attention");
    assert!(last["message"].as_str().unwrap().contains("incoming/42"));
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
    // Two more: the sorter's and the admin's.
    assert_eq!(names(&bench.dir.join("incoming")).len(), 3_004);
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
            assert!(!line.contains('\u{1b}'), "colour codes: {line:?}");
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
        for key in [KEY, "another-key"] {
            assert!(!text.contains(key), "{text}");
        }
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

#[tokio::test(flavor = "multi_thread")]
async fn the_log_names_every_folder_without_an_order() {
    let bench = Bench::new().await;
    for n in 1..=25 {
        bench.put(&format!("own/Album {n:02}/1.flac"), b"");
        bench.put(&format!("own/{}/.done", 100 + n), b"");
    }
    let sorter = Process::start(&mut bench.command(&[]));
    sorter.wait_for("own/Album 25");
    sorter.wait_for("own/125");
}

/// Killed while it sorts, and then other files come for the same order.
#[tokio::test(flavor = "multi_thread")]
async fn a_new_delivery_after_a_kill_is_sorted_too() {
    let bench = Bench::new().await;
    bench.deliver(42, 1..=3);
    // Whoever has the proxy could read the key.
    let mut command = bench.command(&[]);
    command
        .env("HTTP_PROXY", "http://127.0.0.1:1")
        .env("http_proxy", "http://127.0.0.1:1");
    let process = Process::start(&mut command);
    process.wait_for("connected to Starr");
    let runs = || {
        let names = names(&bench.dir.join("music/.starr-sort"));
        names
            .iter()
            .filter(|name| Uuid::try_parse(name).is_ok())
            .count()
    };
    let until = Instant::now() + Duration::from_secs(60);
    while runs() == 0 {
        assert!(Instant::now() < until, "never began");
        std::thread::sleep(Duration::from_millis(1));
    }
    // Kills it.
    drop(process);
    assert_eq!(bench.statuses(42), ["sorting"]);
    fs::remove_file(bench.dir.join("incoming/42/.done")).unwrap();
    bench.deliver(42, [4]);
    rounds(&mut bench.sorter()).await;
    assert_eq!(bench.album(42), ALL);
    assert_eq!(bench.last(42).0, "sorted");
    assert!(!bench.is_there("incoming/42"));
}

/// What is there now, as numbers; a Starr that does not know them yet gets
/// the report without.
#[tokio::test]
async fn starr_hears_which_edition_is_there_and_what_it_lacks() {
    for old in [false, true] {
        let bench = Bench::new().await;
        bench.fake(|fake| fake.no_album = old);
        bench.deliver(42, 1..=3);
        rounds(&mut bench.sorter()).await;
        assert_eq!(bench.statuses(42), ["sorting", "sorted"]);
        let album = json!({ "edition": Uuid::from_u128(4_200), "tracks": 4,
                            "missing": { "count": 1, "first": ["4 Tone 4x"] } });
        let told = bench.fake(|fake| fake.reports.last().unwrap().1.clone());
        assert_eq!(told.get("album"), (!old).then_some(&album));
        assert!(!bench.is_there("incoming/42"));
        // The same files again: there already.
        bench.deliver(42, 1..=3);
        rounds(&mut bench.sorter()).await;
        let told = bench.fake(|fake| fake.reports.last().unwrap().1.clone());
        assert_eq!(told["status"], "sorted");
        assert_eq!(told.get("album"), (!old).then_some(&album));
    }
}

/// What was set aside: the names without the random end.
fn aside(bench: &Bench) -> Vec<String> {
    let names = names(&bench.dir.join("incoming/.starr-returned"));
    let names = names.into_iter();
    names
        .map(|name| name.rsplit_once('-').unwrap().0.to_owned())
        .collect()
}

fn today() -> String {
    chrono::Utc::now().date_naive().to_string()
}

#[tokio::test]
async fn what_an_adapter_left_behind_is_set_aside() {
    let bench = Bench::new().await;
    bench.put("42/CD1/01.flac", b"half");
    bench.put("43/01.flac", b"all");
    bench.mark(43);
    // Only the first two are left over.
    bench.put("44/01.flac", b"loading");
    bench.put("own/42/01.flac", b"mine");
    bench.put("own/43/01.flac", b"mine");
    bench.mark("own/43");
    bench.put("042/01.flac", b"mine");
    bench.put("42nd Street/01.flac", b"mine");
    fs::write(bench.dir.join("incoming/45"), "a file").unwrap();
    std::os::unix::fs::symlink(
        bench.dir.join("incoming/own"),
        bench.dir.join("incoming/46"),
    )
    .unwrap();
    bench.fake(|fake| fake.abandoned = Some(vec![42, 43, 45, 46, 47]));
    let before = names(&bench.dir.join("incoming"));
    rounds(&mut bench.sorter()).await;
    let day = today();
    assert_eq!(aside(&bench), [format!("{day}-42"), format!("{day}-43")]);
    let mut after = names(&bench.dir.join("incoming"));
    after.extend(["42".to_owned(), "43".to_owned()]);
    after.sort();
    assert_eq!(after, before);
    for file in ["own/42/01.flac", "own/43/01.flac", "own/43/.done"] {
        assert!(bench.is_there(&format!("incoming/{file}")), "{file}");
    }
    let returned = bench.dir.join("incoming/.starr-returned");
    let half = names(&returned).into_iter().find(|n| n.contains("-42-"));
    let half = returned.join(half.unwrap()).join("CD1/01.flac");
    assert_eq!(fs::read(half).unwrap(), b"half");
    // Starr hears nothing of it.
    assert_eq!(bench.fake(|fake| fake.reports.len()), 0);
}

#[tokio::test]
async fn nothing_is_set_aside_before_a_day_of_rest() {
    let bench = Bench::new().await;
    bench.put("42/01.flac", b"half");
    // Files keep the time of the original.
    let file = fs::File::options()
        .write(true)
        .open(bench.dir.join("incoming/42/01.flac"))
        .unwrap();
    file.set_modified(std::time::SystemTime::now() - Duration::from_hours(72))
        .unwrap();
    bench.fake(|fake| fake.abandoned = Some(vec![42]));
    let idle = Timing::default().idle;
    assert_eq!(idle, Duration::from_hours(24));
    rounds(&mut bench.sorter_with(Timing { idle, ..NOW })).await;
    assert!(bench.is_there("incoming/42/01.flac"));
    assert_eq!(aside(&bench), [""; 0]);
}

/// Not known to Starr, an earlier Starr, or one that does not answer.
#[tokio::test]
async fn without_the_word_of_starr_all_is_left_alone() {
    for abandoned in [None, Some(vec![]), Some(vec![41, 420])] {
        let bench = Bench::new().await;
        bench.put("42/01.flac", b"half");
        bench.fake(|fake| fake.abandoned = abandoned);
        rounds(&mut bench.sorter()).await;
        assert!(bench.is_there("incoming/42/01.flac"));
    }
    // Silent the first time it is asked, or the second.
    for asked in [0, 1] {
        let bench = Bench::new().await;
        bench.put("42/01.flac", b"half");
        bench.fake(|fake| {
            fake.abandoned = Some(vec![42]);
            fake.at_open = Some((
                asked,
                Box::new(|fake| fake.instead = Some(ResponseTemplate::new(502))),
            ));
        });
        // An order that can be sorted does not wait for it.
        bench.deliver(43, 1..=4);
        let mut sorter = bench.sorter();
        round(&mut sorter).await;
        assert!(bench.fake(|fake| fake.at_open.is_none()));
        assert!(bench.is_there("incoming/42/01.flac"), "{asked}");
        // Not only half a day later.
        rounds(&mut sorter).await;
        assert!(!bench.is_there("incoming/42"), "{asked}");
        assert_eq!(bench.album(43), ALL);
    }
}

/// Between two questions the album is ordered again, or an adapter begins.
#[tokio::test]
async fn a_folder_that_is_used_again_at_the_last_moment_stays() {
    let ordered: fn(&mut Fake) = |fake| fake.abandoned = Some(vec![]);
    let written: fn(&mut Fake) = |fake| {
        fs::write(fake.incoming.join("42/02.flac"), "more").unwrap();
    };
    let emptied: fn(&mut Fake) = |fake| {
        fs::remove_dir_all(fake.incoming.join("42")).unwrap();
        fs::create_dir(fake.incoming.join("42")).unwrap();
    };
    for then in [ordered, written, emptied] {
        let bench = Bench::new().await;
        bench.put("42/01.flac", b"half");
        bench.fake(|fake| {
            fake.abandoned = Some(vec![42]);
            fake.at_open = Some((1, Box::new(then)));
        });
        rounds(&mut bench.sorter()).await;
        assert!(bench.is_there("incoming/42"));
        assert_eq!(aside(&bench), [""; 0]);
    }
    // Gone meanwhile: nothing to do, and no trouble.
    let bench = Bench::new().await;
    bench.put("42/01.flac", b"half");
    bench.fake(|fake| {
        fake.abandoned = Some(vec![42]);
        let gone = |fake: &mut Fake| fs::remove_dir_all(fake.incoming.join("42")).unwrap();
        fake.at_open = Some((1, Box::new(gone)));
    });
    rounds(&mut bench.sorter()).await;
    assert_eq!(aside(&bench), [""; 0]);
}

/// The sorter has it by now, whatever else Starr says.
#[tokio::test]
async fn an_order_of_the_sorter_is_never_left_over() {
    let bench = Bench::new().await;
    bench.put("42/01.flac", b"coming");
    bench.fake(|fake| {
        fake.orders.insert(42, Some("delivered"));
        fake.abandoned = Some(vec![42]);
    });
    rounds(&mut bench.sorter()).await;
    assert!(bench.is_there("incoming/42/01.flac"));
}

/// The kinds of what was decided, by the last report.
fn decided(bench: &Bench) -> Vec<String> {
    let told = bench.fake(|fake| fake.reports.last().unwrap().1.clone());
    let decisions = told["decisions"].as_array().cloned().unwrap_or_default();
    let kind = |decision: &Value| decision["kind"].as_str().unwrap().to_owned();
    decisions.iter().map(kind).collect()
}

/// A Starr that does not know of it gets the same outcome without.
#[tokio::test]
async fn starr_hears_what_was_decided_and_what_had_come() {
    for (no_decisions, no_album) in [(false, false), (true, false), (true, true)] {
        let bench = Bench::new().await;
        bench.fake(|fake| (fake.no_decisions, fake.no_album) = (no_decisions, no_album));
        bench.put("42/05 - Something quite different.flac", &tone());
        bench.deliver(42, 1..=4);
        rounds(&mut bench.sorter()).await;
        assert_eq!(bench.statuses(42), ["sorting", "sorted"]);
        assert_eq!(bench.album(42), ALL);
        let told = bench.fake(|fake| fake.reports.last().unwrap().1.clone());
        assert_eq!(told.get("album").is_some(), !no_album);
        assert_eq!(told.get("delivered").is_some(), !no_decisions);
        if no_decisions {
            assert_eq!(told.get("decisions"), None);
            continue;
        }
        assert_eq!(decided(&bench), ["files_left"]);
        let left = &told["decisions"][0]["left"];
        assert_eq!(
            left,
            &json!({ "count": 1, "first": ["05 - Something quite different.flac"] })
        );
        assert_eq!(told["delivered"]["count"], 5);
        assert_eq!(told["delivered"]["files"][4]["track"], Value::Null);
    }
}

/// What goes back says why, also to a Starr that takes only the outcome.
#[tokio::test]
async fn what_goes_back_says_why() {
    for old in [false, true] {
        let bench = Bench::new().await;
        // A track is much longer than what comes.
        bench.fake(|fake| {
            fake.length = Some(200_000);
            fake.no_decisions = old;
        });
        bench.deliver(42, 1..=4);
        rounds(&mut bench.sorter()).await;
        assert_eq!(bench.last(42), is("returned", "incomplete"));
        assert_eq!(bench.lie(".starr-returned").len(), 1);
        let kinds = if old { vec![] } else { vec!["other_length"] };
        assert_eq!(decided(&bench), kinds);
    }
    // Whoever brought the same length before was right, if it was another.
    let bench = Bench::new().await;
    let heard: Vec<Value> = (1..=4)
        .map(|at| json!({ "recording": Uuid::from_u128(4_250 + at), "lengthMs": 8_000 }))
        .collect();
    bench.fake(|fake| {
        fake.length = Some(200_000);
        fake.extra.insert("earlierLengths", heard.into());
    });
    bench.deliver(42, 1..=4);
    rounds(&mut bench.sorter()).await;
    assert_eq!(bench.last(42), is("sorted", ""));
    assert_eq!(decided(&bench), ["lengths_believed"]);
}

/// Files that went back are looked at once more on Starr's word, and never
/// go back again.
#[tokio::test]
async fn what_went_back_is_asked_about_on_starrs_word() {
    for (there, restart) in [(true, false), (true, true), (false, false)] {
        let bench = Bench::new().await;
        if there {
            for at in 1..=4 {
                let name = format!("0{at} - {}.flac", other(at));
                bench.put(
                    &format!(".starr-returned/{}-42-7-0a1b2c3d/{name}", today()),
                    &tone(),
                );
            }
            bench.mark(format!(".starr-returned/{}-42-7-0a1b2c3d", today()));
        }
        // Another delivery, and one of an earlier sorter.
        for name in ["42-6-0a1b2c3d", "42-0a1b2c3d"] {
            bench.put(&format!(".starr-returned/{}-{name}/no.txt", today()), b"no");
        }
        bench.fake(|fake| {
            fake.extra.insert("revived", json!(7));
            fake.orders.insert(42, Some("delivered"));
            if restart {
                fake.lose.push("sorting");
            }
        });
        let mut sorter = bench.sorter();
        round(&mut sorter).await;
        if restart {
            sorter = bench.sorter();
        }
        rounds(&mut sorter).await;
        rounds(&mut sorter).await;
        if there {
            assert_eq!(bench.last(42), is("unclear", "not_all_fit"));
            assert_eq!(bench.lie("42").len(), 5);
        } else {
            assert_eq!(bench.last(42), is("returned", "incomplete"));
            assert!(!bench.is_there("incoming/42"));
        }
        assert_eq!(bench.lie(".starr-returned").len(), 2);
    }
}

/// The list is old: by now a service has the album, and writes there.
#[tokio::test]
async fn nothing_is_brought_back_that_starr_does_not_confirm() {
    let bench = Bench::new().await;
    // Of today: after 30 days the sorter deletes it.
    let returned = format!("{}-42-7-0a1b2c3d", today());
    bench.put(&format!(".starr-returned/{returned}/old.flac"), &tone());
    bench.put("42/01 - Tone 1x.flac", &tone());
    bench.fake(|fake| {
        fake.extra.insert("revived", json!(7));
        fake.orders.insert(42, Some("delivered"));
        fake.withdraw.push("sorting");
    });
    rounds(&mut bench.sorter()).await;
    assert_eq!(bench.lie("42"), ["01 - Tone 1x.flac"]);
    assert_eq!(bench.lie(".starr-returned"), [returned]);
}

impl Bench {
    /// What the last `sorted` said can be taken back.
    fn run(&self) -> Value {
        let reports = self.fake(|fake| fake.reports.clone());
        let sorted = reports
            .iter()
            .rfind(|(_, body)| body["status"] == "sorted")
            .unwrap();
        sorted.1["holds"]["run"].clone()
    }

    fn takes_back(&self, kind: &str, run: &Value) {
        self.fake(|fake| {
            fake.corrections.push(json!({
                "id": Uuid::new_v4(), "order": 42, "releaseGroup": album_id(42),
                "kind": kind, "run": run,
            }));
        });
    }

    /// State, code and returned files of what came of it.
    fn corrected(&self) -> Vec<Value> {
        let all = self.fake(|fake| fake.corrected.clone());
        all.iter()
            .map(|(_, body)| json!([body["state"], body["code"], body["returned"]]))
            .collect()
    }
}

/// Also when the answer is lost, or another process takes over: it is done
/// once, and Starr hears the same.
#[tokio::test]
async fn what_an_admin_takes_back_moves_once() {
    for lost in [false, true] {
        let bench = Bench::new().await;
        bench.deliver(42, 1..=4);
        let mut sorter = bench.sorter();
        rounds(&mut sorter).await;
        let run = bench.run();
        bench.takes_back("wrong", &run);
        if lost {
            let open = bench.fake(|fake| fake.corrections.clone());
            bench.fake(|fake| fake.deaf.push("corrected"));
            round(&mut sorter).await;
            assert_eq!(bench.album(42), [""; 0]);
            bench.fake(|fake| fake.corrections = open);
            sorter = bench.sorter();
        }
        rounds(&mut sorter).await;
        assert_eq!(bench.album(42), [""; 0]);
        let done = json!(["done", null, 0]);
        assert_eq!(bench.corrected(), vec![done; 1 + usize::from(lost)]);
        let told = bench.fake(|fake| fake.corrected.last().unwrap().1.clone());
        assert_eq!(told["holds"]["bin"]["files"]["count"], 4, "{told}");
        assert_ne!(told["holds"]["run"], run);

        // The state before is gone; the one now returns.
        bench.takes_back("put_back", &run);
        rounds(&mut sorter).await;
        assert_eq!(bench.album(42), [""; 0]);
        let last = bench.corrected().last().unwrap().clone();
        assert_eq!(last, json!(["refused", "changed", 0]));
        bench.takes_back("put_back", &told["holds"]["run"]);
        rounds(&mut sorter).await;
        assert_eq!(bench.album(42), ALL);
        let last = bench.corrected().last().unwrap().clone();
        assert_eq!(last, json!(["done", null, 4]));
    }
}

impl Bench {
    fn asks(&self, run: &Value, choose: &Value) {
        self.fake(|fake| {
            let mut task = json!({
                "id": Uuid::new_v4(), "order": 42, "releaseGroup": album_id(42), "run": run,
            });
            if !choose.is_null() {
                task["choose"] = choose.clone();
            }
            fake.editions.push(task);
        });
    }

    fn told(&self) -> Value {
        self.fake(|fake| fake.corrected.last().unwrap().1.clone())
    }

    /// Chooses the only edition there is, as if it were another one.
    async fn becomes(&self, sorter: &mut Sorter, run: &Value) -> Value {
        self.asks(run, &Value::Null);
        rounds(sorter).await;
        let offer = self.told()["editions"]["editions"][0].clone();
        self.asks(
            run,
            &json!({ "edition": offer["edition"], "plan": offer["plan"] }),
        );
        rounds(sorter).await;
        self.told()
    }
}

/// Nobody waits for an answer to it but the admin.
#[tokio::test]
async fn deliveries_do_not_wait_for_a_look() {
    let bench = Bench::new().await;
    bench.fake(|fake| fake.special.push("no_editions_now"));
    bench.asks(&json!(Uuid::new_v4()), &Value::Null);
    bench.deliver(42, 1..=4);
    rounds(&mut bench.sorter()).await;
    assert_eq!(bench.last(42), is("sorted", ""));
    assert_eq!(bench.fake(|fake| fake.editions.len()), 1);
}

/// What the edition had no track for lies where the service brought it.
#[tokio::test]
async fn a_look_finds_the_files_left_over() {
    let bench = Bench::new().await;
    // With a checksum of its own: the same audio counts once.
    let mut fifth = tone();
    fifth[26] ^= 1;
    bench.put("42/05 - Tone 5x.flac", &fifth);
    bench.deliver(42, 1..=4);
    let mut sorter = bench.sorter();
    rounds(&mut sorter).await;
    assert_eq!(bench.last(42), is("sorted", ""));
    assert_eq!(bench.album(42), ALL);
    bench.fake(|fake| {
        let mut editions = details_json(42, None, 2, fake)["editions"].clone();
        let tracks = &mut editions[0]["media"][0]["tracks"];
        let mut fifth = tracks[3].clone();
        fifth["id"] = json!(Uuid::from_u128(4_299));
        fifth["recording"] = json!(Uuid::from_u128(4_298));
        fifth["position"] = json!(5);
        fifth["title"] = json!("Tone 5x");
        tracks.as_array_mut().unwrap().push(fifth);
        editions[0]["tracks"] = json!(5);
        fake.brief.insert("editions", editions);
    });
    bench.asks(&bench.run(), &Value::Null);
    rounds(&mut sorter).await;
    let offer = bench.told()["editions"]["editions"][0].clone();
    assert_eq!((&offer["fit"], &offer["added"]), (&json!(5), &json!(1)));
}

/// It was done, but Starr did not hear it, and now it has no edition of the
/// album any more.
#[tokio::test]
async fn a_choice_that_was_carried_out_is_not_called_refused() {
    let bench = Bench::new().await;
    bench.deliver(42, 1..=4);
    let mut sorter = bench.sorter();
    rounds(&mut sorter).await;
    let run = bench.run();
    bench.asks(&run, &Value::Null);
    rounds(&mut sorter).await;
    let offer = bench.told()["editions"]["editions"][0].clone();
    bench.asks(
        &run,
        &json!({ "edition": offer["edition"], "plan": offer["plan"] }),
    );
    let open = bench.fake(|fake| {
        fake.deaf.push("corrected");
        fake.editions.clone()
    });
    round(&mut sorter).await;
    assert_eq!(bench.told()["state"], "done");
    bench.fake(|fake| {
        fake.editions = open;
        fake.brief.insert("editions", json!([]));
    });
    let mut sorter = bench.sorter();
    rounds(&mut sorter).await;
    assert_eq!(bench.told()["state"], "done", "{}", bench.told());
    // A look finds none, and says so.
    bench.asks(&bench.told()["holds"]["run"], &Value::Null);
    rounds(&mut sorter).await;
    assert_eq!(bench.told()["code"], "no_editions");
}

/// A Starr that knows no other editions hears all but that.
#[tokio::test]
async fn an_earlier_starr_hears_what_was_put_back_after_a_choice() {
    let bench = Bench::new().await;
    bench.deliver(42, 1..=4);
    let mut sorter = bench.sorter();
    rounds(&mut sorter).await;
    let told = bench.becomes(&mut sorter, &bench.run()).await;
    assert_eq!(told["holds"]["bin"]["same"], true, "{told}");
    bench.fake(|fake| fake.special.push("no_same"));
    bench.takes_back("put_back", &told["holds"]["run"]);
    rounds(&mut sorter).await;
    let told = bench.told();
    assert_eq!(
        (&told["state"], &told["returned"]),
        (&json!("done"), &json!(4))
    );
    assert_eq!(told["holds"]["bin"].get("same"), None);
    assert_eq!(bench.fake(|fake| fake.corrections.len()), 0);
}

/// Files moved after somebody asked: the look is at those there now, not a
/// "changed" that nobody understands.
#[tokio::test]
async fn a_look_waits_for_the_files_that_are_to_move() {
    // Which of the two comes first is chance.
    for _ in 0..4 {
        let bench = Bench::new().await;
        bench.deliver(42, 1..=4);
        let mut sorter = bench.sorter();
        rounds(&mut sorter).await;
        let told = bench.becomes(&mut sorter, &bench.run()).await;
        let run = &told["holds"]["run"];
        let before = bench.corrected().len();
        bench.asks(run, &Value::Null);
        bench.takes_back("put_back", run);
        round(&mut sorter).await;
        // As Starr does: the same look, at what is there now.
        let now = bench.fake(|fake| {
            let moved = fake
                .corrected
                .iter()
                .rfind(|(_, body)| body["returned"] == 4);
            let now = moved.unwrap().1["holds"]["run"].clone();
            for open in &mut fake.editions {
                open["run"] = now.clone();
            }
            now
        });
        assert_ne!(now, *run);
        rounds(&mut sorter).await;
        let after = bench.corrected().split_off(before);
        assert!(after.iter().all(|said| said[0] == "done"), "{after:?}");
        assert_eq!(after.len(), 2);
    }
}

/// A delivery of the album waits until the files are as the admin wants them,
/// and so does one whose word this sorter does not know.
#[tokio::test]
async fn an_album_is_not_sorted_while_its_files_are_to_move() {
    let bench = Bench::new().await;
    bench.takes_back("something_later", &json!(Uuid::new_v4()));
    bench.deliver(42, 1..=4);
    bench.deliver(43, 1..=4);
    let mut sorter = bench.sorter();
    rounds(&mut sorter).await;
    assert_eq!(bench.statuses(42), [""; 0]);
    assert_eq!(bench.statuses(43).last().unwrap(), "sorted");
    assert_eq!(bench.corrected(), [Value::Null; 0]);
    bench.fake(|fake| fake.corrections.clear());
    rounds(&mut sorter).await;
    assert_eq!(bench.statuses(42).last().unwrap(), "sorted");
}

/// A Starr from before takes the outcome without, and keeps all the rest.
#[tokio::test]
async fn an_earlier_starr_does_not_hear_what_can_be_taken_back() {
    for old in [false, true] {
        let bench = Bench::new().await;
        if old {
            bench.fake(|fake| fake.special.push("no_holds"));
        }
        bench.deliver(42, 1..=4);
        rounds(&mut bench.sorter()).await;
        assert_eq!(bench.last(42), is("sorted", ""));
        let told = bench.fake(|fake| fake.reports.last().unwrap().1.clone());
        assert_eq!(told.get("holds").is_some(), !old);
        assert!(told.get("delivered").is_some() && told.get("album").is_some());
    }
}

impl Bench {
    /// The album is there with its four tracks, and comes as an edition with
    /// one more. `servers`: Starr leaves it to the sorter; `None`: it does
    /// not, or is an earlier one.
    async fn longer_edition(&self, servers: Option<Value>) -> Sorter {
        self.deliver(42, 1..=4);
        let mut sorter = self.sorter();
        rounds(&mut sorter).await;
        assert_eq!(self.album(42), ALL);
        self.fake(|fake| {
            let mut editions = details_json(42, None, 2, fake)["editions"].take();
            let mut longer = editions[0].clone();
            longer["id"] = json!(LONGER);
            longer["tracks"] = json!(5);
            let tracks = longer["media"][0]["tracks"].as_array_mut().unwrap();
            tracks.push(tracks[3].clone());
            (tracks[4]["position"], tracks[4]["title"]) = (json!(5), json!("Tone 5x"));
            for (track, id) in tracks.iter_mut().zip(9_000_u128..) {
                track["id"] = json!(Uuid::from_u128(id));
            }
            tracks[4]["recording"] = json!(Uuid::from_u128(9_100));
            editions.as_array_mut().unwrap().push(longer);
            fake.brief.insert("editions", editions);
            fake.delivery = 1;
            fake.fresh.push(42);
            fake.reports.clear();
        });
        self.leave(servers);
        self.deliver(42, 1..=5);
        sorter
    }

    fn leave(&self, servers: Option<Value>) {
        self.fake(|fake| {
            fake.brief.remove("oldFiles");
            if let Some(servers) = servers {
                let leave = json!({ "servers": servers });
                fake.brief.insert("oldFiles", leave);
            }
        });
    }

    fn in_bin(&self) -> usize {
        let files = Command::new("find")
            .arg(self.dir.join("bin"))
            .args(["-name", "*.flac"])
            .output()
            .unwrap();
        String::from_utf8(files.stdout).unwrap().lines().count()
    }

    fn last_told(&self) -> Value {
        self.fake(|fake| fake.reports.last().unwrap().1.clone())
    }

    /// The admin is asked, and nothing was moved.
    fn assert_asked(&self) {
        assert_eq!(self.last(42), is("unclear", "other_edition"));
        assert!(self.last_told()["findings"]["replacement"].is_object());
        assert_eq!((self.album(42).len(), self.in_bin()), (4, 0));
        assert!(self.is_there("incoming/42/.done"));
        assert_eq!(self.lie(".starr-returned"), [""; 0]);
    }

    fn assert_replaced(&self) {
        assert_eq!(self.last(42), is("sorted", ""));
        assert_eq!(
            (self.album(42).len(), self.in_bin()),
            (5, 4),
            "{}",
            self.last_told()
        );
    }

    fn assert_kept(&self) {
        assert_eq!(self.last(42), is("sorted", ""));
        assert_eq!(decided(self), ["kept_old"]);
        assert_eq!((self.album(42).len(), self.in_bin()), (4, 0));
        assert!(!self.is_there("incoming/42"));
        assert_eq!(aside(self), [format!("{}-42-1", today())]);
    }
}

const LONGER: Uuid = Uuid::from_u128(4_299);

/// Old files go without a question where Starr leaves it to the sorter; an
/// earlier Starr does not know how, and an admin is asked.
#[tokio::test]
async fn old_files_go_by_themselves_only_on_starrs_leave() {
    let bench = Bench::new().await;
    let servers = json!(["jellyfin", "navidrome"]);
    let mut sorter = bench.longer_edition(Some(servers)).await;
    rounds(&mut sorter).await;
    bench.assert_replaced();
    assert_eq!(decided(&bench), ["replaced_old"]);
    let told = bench.last_told();
    let decision = &told["decisions"][0];
    assert_eq!(decision["edition"]["id"], json!(LONGER));
    assert_eq!(decision["others"][0]["fit"], 4);
    assert_eq!(decision["old"], json!({ "count": 4, "first": ALL }));
    assert_eq!(told["holds"]["replaced"], true);

    let bench = Bench::new().await;
    let mut sorter = bench.longer_edition(None).await;
    rounds(&mut sorter).await;
    bench.assert_asked();
}

/// What Starr says right before the move counts, not what it said before.
#[tokio::test]
async fn a_music_server_that_comes_before_the_move_is_asked_about() {
    for (now, stays) in [
        (Some(json!(["another", "navidrome"])), true),
        // Nobody can tell what Emby read in files that came without tags.
        (Some(json!(["emby", "navidrome"])), true),
        (Some(json!(["jellyfin", "navidrome"])), false),
        (None, false),
    ] {
        let bench = Bench::new().await;
        let mut sorter = bench.longer_edition(Some(json!(["navidrome"]))).await;
        let binned = bench.dir.join("bin/starr-bin");
        let is_asked = now.is_none();
        let answer = now.clone();
        bench.fake(|fake| {
            let comes = move |fake: &mut Fake| {
                assert_eq!(names(&binned), [""; 0]);
                fake.brief.remove("oldFiles");
                if let Some(servers) = answer {
                    fake.brief.insert("oldFiles", json!({ "servers": servers }));
                }
                None
            };
            fake.at_sorting = Some((1, Box::new(comes)));
        });
        // Up to the answer: with other servers than those of the plan,
        // nothing moves.
        for _ in 0..8 {
            round(&mut sorter).await;
            if bench.fake(|fake| fake.at_sorting.is_none()) {
                break;
            }
        }
        assert_eq!((bench.album(42).len(), bench.in_bin()), (4, 0), "{now:?}");
        rounds(&mut sorter).await;
        if is_asked {
            bench.assert_asked();
        } else if stays {
            bench.assert_kept();
        } else {
            bench.assert_replaced();
        }
    }
}

/// The old files are the whole album: they settle the order, and what came is
/// set aside.
#[tokio::test]
async fn a_whole_album_stays_where_something_would_be_lost() {
    let bench = Bench::new().await;
    let mut sorter = bench.longer_edition(Some(json!([]))).await;
    rounds(&mut sorter).await;
    bench.assert_kept();
    assert_eq!(bench.statuses(42), ["sorting", "sorted"]);
    let told = bench.last_told();
    let decision = &told["decisions"][0];
    assert_eq!(decision["reason"], "not_allowed");
    assert_eq!(decision["old"]["count"], 4);
    assert_eq!(decision["edition"]["fit"], 5);
    assert_eq!(told["album"]["tracks"], 4);
    let files = told["delivered"]["files"].as_array().unwrap();
    assert!(files.len() == 5 && files.iter().all(|file| file["audio"].is_string()));
}

/// A report that is lost goes again. After a restart nobody can tell what it
/// was decided on: the files return, and an admin is asked. If only the answer
/// was lost, Starr knows.
#[tokio::test]
async fn a_lost_word_on_old_files_that_stay_is_made_up_for() {
    for restart in [false, true] {
        for deaf in [false, true] {
            let bench = Bench::new().await;
            let mut sorter = bench.longer_edition(Some(json!([]))).await;
            bench.fake(|fake| {
                let list = if deaf { &mut fake.deaf } else { &mut fake.lose };
                list.push("sorted");
            });
            for _ in 0..8 {
                round(&mut sorter).await;
                if bench.fake(|fake| fake.deaf.is_empty() && fake.lose.is_empty()) {
                    break;
                }
            }
            let pending = names(&bench.dir.join("incoming/.starr-returned"));
            assert_eq!(pending, ["pending-42-1-kept_old"]);
            if restart {
                sorter = bench.sorter();
            }
            rounds(&mut sorter).await;
            if restart && !deaf {
                bench.assert_asked();
            } else {
                bench.assert_kept();
            }
        }
    }
}

/// Starr does not take it: another one would not know where the files are.
#[tokio::test]
async fn a_whole_album_that_starr_does_not_let_stay_is_told() {
    for old in [false, true] {
        let bench = Bench::new().await;
        let mut sorter = bench.longer_edition(Some(json!([]))).await;
        bench.fake(|fake| {
            fake.no_decisions = old;
            if !old {
                fake.at_sorting = Some((
                    0,
                    Box::new(|fake| {
                        // An admin says something now.
                        fake.withdraw.push("sorted");
                        None
                    }),
                ));
            }
        });
        rounds(&mut sorter).await;
        assert_eq!(bench.statuses(42), ["sorting"]);
        assert_eq!((bench.album(42).len(), bench.in_bin()), (4, 0));
        assert_eq!(bench.lie("42").len(), 6);
        assert_eq!(bench.lie(".starr-returned"), [""; 0]);
        let state = if old { "attention" } else { "ready" };
        assert_eq!(bench.last_hello()["state"], state);
    }
}

/// Files somebody touched, or that an admin had a word on, are no longer for
/// the sorter alone; nor is anything after a restart in the middle.
#[tokio::test]
async fn nothing_is_decided_about_old_files_once_an_admin_was_there() {
    let all = || Some(json!(["navidrome"]));
    // Changed since the service brought them.
    let bench = Bench::new().await;
    let mut sorter = bench.longer_edition(all()).await;
    round(&mut sorter).await;
    bench.put("42/notes.txt", b"x");
    let at_cover = bench.dir.join("incoming/42/more.txt");
    bench.fake(|fake| fake.add_at_cover = Some(at_cover));
    rounds(&mut sorter).await;
    rounds(&mut sorter).await;
    bench.assert_asked();

    // Brought by an admin.
    let bench = Bench::new().await;
    let mut sorter = bench.longer_edition(all()).await;
    fs::create_dir_all(bench.dir.join("incoming/own")).unwrap();
    let incoming = bench.dir.join("incoming");
    fs::rename(incoming.join("42"), incoming.join("own/42")).unwrap();
    rounds(&mut sorter).await;
    assert_eq!(bench.last(42), is("unclear", "other_edition"));
    assert_eq!(bench.in_bin(), 0);

    // Answered before, another album before, or files that went back.
    let words: [fn(&mut Fake); 3] = [
        |fake| {
            fake.decision =
                Some(json!({ "id": "one", "basis": "", "edition": null, "replace": null }));
        },
        |fake| fake.again = Some("wrong_album"),
        |fake| {
            fake.extra.insert("revived", json!(7));
        },
    ];
    for word in words {
        let bench = Bench::new().await;
        let mut sorter = bench.longer_edition(all()).await;
        bench.fake(word);
        rounds(&mut sorter).await;
        bench.assert_asked();
    }

    // The admin was asked before Starr left it to the sorter: the question
    // stands.
    let bench = Bench::new().await;
    drop(bench.longer_edition(None).await);
    let mut sorter = bench.sorter_with(Timing {
        whole_list: Duration::ZERO,
        ..NOW
    });
    rounds(&mut sorter).await;
    bench.assert_asked();
    bench.leave(all());
    rounds(&mut sorter).await;
    bench.assert_asked();

    // Another process begins in the middle.
    let bench = Bench::new().await;
    drop(bench.longer_edition(all()).await);
    bench.fake(|fake| fake.orders.insert(42, Some("sorting")));
    rounds(&mut bench.sorter()).await;
    bench.assert_asked();
}

/// An admin takes a delivery that was set aside, but the folder has all of
/// its tracks, and Starr has no record of them: it is asked, not done.
#[tokio::test]
async fn what_an_admin_takes_is_not_called_done_before_it_is() {
    let bench = Bench::new().await;
    bench.deliver(42, 1..=4);
    rounds(&mut bench.sorter()).await;
    let audio: Vec<Value> = bench.fake(|fake| {
        let files = &fake.reports.last().unwrap().1["delivered"]["files"];
        let files = files.as_array().unwrap().iter();
        files.map(|file| file["audio"].clone()).collect()
    });
    bench.fake(|fake| {
        let take = json!({ "edition": Uuid::from_u128(4_200), "audio": audio });
        fake.brief.insert("take", take);
        fake.delivery = 1;
    });
    bench.deliver(42, 1..=4);
    rounds(&mut bench.sorter()).await;
    assert_eq!(bench.last(42), is("unclear", "already_there"));
}

/// The same files as before go back with the code of the first time; those
/// of the admin, and other files, are not measured by it.
#[tokio::test]
async fn files_that_were_refused_before_go_back_at_once() {
    let audio = {
        let bench = Bench::new().await;
        bench.deliver(42, 1..=4);
        rounds(&mut bench.sorter()).await;
        let told = bench.fake(|fake| fake.reports.last().unwrap().1.clone());
        let files = told["delivered"]["files"].as_array().unwrap().clone();
        files
            .iter()
            .map(|file| file["audio"].clone())
            .collect::<Vec<_>>()
    };
    for (reason, code) in [("wrong", "wrong_album"), ("poor", "incomplete")] {
        let bench = Bench::new().await;
        let refused = json!([{ "reason": reason, "audio": audio }]);
        bench.fake(|fake| fake.brief.insert("refused", refused));
        bench.deliver(42, 1..=4);
        rounds(&mut bench.sorter()).await;
        assert_eq!(bench.last(42), is("returned", code));
        assert_eq!(decided(&bench), ["rejected_before"]);
        assert_eq!(bench.album(42), [""; 0]);
        assert_eq!(bench.lie(".starr-returned").len(), 1);
    }
    let bench = Bench::new().await;
    let refused = json!([{ "reason": "wrong", "audio": audio }]);
    bench.fake(|fake| fake.brief.insert("refused", refused));
    for at in 1..=4 {
        bench.put(&format!("own/42/0{at} - Tone {at}x.flac"), &tone());
    }
    bench.mark("own/42");
    bench.fake(|fake| fake.orders.insert(42, None));
    rounds(&mut bench.sorter()).await;
    assert_eq!(bench.album(42), ALL);
}

/// While it is paused, Starr does not say what admins took back: the files
/// for it may be the ones that would go.
#[tokio::test]
async fn a_paused_sorter_keeps_what_is_in_the_bin() {
    let bench = Bench::new().await;
    bench.fake(|fake| fake.special.push("paused"));
    let old = bench.dir.join("bin/starr-bin/2026-01-01/a");
    fs::create_dir_all(&old).unwrap();
    rounds(&mut bench.sorter()).await;
    assert!(old.exists());
    bench.fake(|fake| fake.special.clear());
    rounds(&mut bench.sorter()).await;
    assert!(!old.exists());
}
