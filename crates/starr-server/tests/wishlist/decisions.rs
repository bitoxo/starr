//! What the admin decides about a delivery that is unclear: an edition, or
//! new files for old ones. Nothing said about other files, an earlier
//! delivery or an earlier question may ever move a file.
#![cfg(unix)]

use super::interface::{WANTED, as_service};
use super::sorting::{FIRST, SECOND, Shop, bring, right, shop};
use super::*;
use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

const ALBUM: &str = "Radiohead/OK Computer (1997)";
const FOREIGN: &str = "00000000-0000-4000-a000-000000000009";

/// Every file below `folder` but the sorter's own, as paths.
fn files(folder: &Path) -> BTreeSet<String> {
    let mut found = BTreeSet::new();
    let mut open = vec![folder.to_path_buf()];
    while let Some(next) = open.pop() {
        for entry in fs::read_dir(next).into_iter().flatten() {
            let path = entry.unwrap().path();
            let name = path.file_name().unwrap().to_str().unwrap();
            if name.starts_with(".starr") {
                continue;
            }
            if path.is_dir() {
                open.push(path);
            } else {
                let path = path.strip_prefix(folder).unwrap();
                found.insert(path.to_str().unwrap().to_owned());
            }
        }
    }
    found
}

impl Shop {
    async fn sorting(&self) -> TestResponse {
        let path = format!("/api/v1/admin/acquisitions/{}/sorting", self.order);
        self.s.admin(get(&path)).await
    }

    /// The open question.
    async fn question(&self) -> Value {
        let res = self.sorting().await;
        assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
        assert!(!res.body["question"].is_null(), "{}", res.raw);
        res.body["question"].clone()
    }

    async fn choose(&self, question: &Value, edition: &str) -> TestResponse {
        let path = format!("/api/v1/admin/acquisitions/{}/sorting/edition", self.order);
        let body = json!({ "question": question["id"], "edition": edition });
        self.s.admin(put(&path, body)).await
    }

    async fn replace(&self, question: &Value) -> TestResponse {
        let path = format!("/api/v1/admin/acquisitions/{}/sorting/replace", self.order);
        let body = json!({ "question": question["id"] });
        self.s.admin(post(&path, body)).await
    }

    async fn start_over(&self) {
        let path = format!("/api/v1/admin/acquisitions/{}/wrong-album", self.order);
        let res = self.s.admin(post(&path, json!({}))).await;
        assert!(res.status.is_success(), "{}", res.raw);
    }

    /// The album's folder has files that do not say what they are.
    fn unknown_files(&self) -> BTreeSet<String> {
        let album = self.folders.music.join(ALBUM);
        bring(&album, 2, |n| format!("Old {n}.flac"));
        fs::remove_file(album.join(".done")).unwrap();
        self.music()
    }

    fn music(&self) -> BTreeSet<String> {
        files(&self.folders.music)
    }

    fn bin(&self) -> BTreeSet<String> {
        files(&self.folders.bin)
    }

    async fn report(&self, body: Value) -> TestResponse {
        self.s.report(&self.key, self.order, body).await
    }

    async fn takes(&self, body: Value, order: &str) {
        self.s.reported(&self.key, self.order, body, order).await;
    }

    /// The order as the sorter reads it.
    async fn order(&self) -> Value {
        let page = self.s.wanted(&self.key, None).await;
        page["orders"][0].clone()
    }
}

fn is(res: &TestResponse, status: StatusCode, code: &str) {
    assert_eq!((res.status, res.code()), (status, code), "{}", res.raw);
}

#[tokio::test]
async fn the_admin_chooses_the_edition_and_the_sorter_goes_on() {
    let mut shop = shop(2).await;
    shop.deliver(3, right).await;
    shop.rounds().await;
    let res = shop.sorting().await;
    assert_eq!(res.body["status"], "unclear", "{}", res.raw);
    assert_eq!(res.body["code"], "several_editions");
    assert_eq!(res.body["delivery"], 1);
    assert_eq!(res.body["decision"], Value::Null);
    let question = shop.question().await;
    assert_eq!(question["editionsKnown"], true);
    assert_eq!(question["replacement"], Value::Null);
    let second = question["candidates"].as_array().unwrap();
    let second = second
        .iter()
        .find(|c| c["edition"]["id"] == SECOND)
        .unwrap();
    assert_eq!(
        second,
        &json!({
            "edition": { "id": SECOND, "title": "OK Computer", "date": "1997-07-01",
                         "country": "JP", "status": "Official", "barcode": null,
                         "formats": ["CD"] },
            "tracks": 4, "fit": 3,
            "missing": { "count": 1, "first": ["1-4 Something of its own"] },
            "left": { "count": 0, "first": [] },
            "reason": "several_editions",
        })
    );

    for foreign in [FOREIGN, "x"] {
        let res = shop.choose(&question, foreign).await;
        is(
            &res,
            StatusCode::UNPROCESSABLE_ENTITY,
            "sorting.edition_not_offered",
        );
    }
    let res = shop.replace(&question).await;
    is(&res, StatusCode::CONFLICT, "sorting.nothing_to_replace");
    let res = shop.choose(&question, SECOND).await;
    assert_eq!(res.status, StatusCode::NO_CONTENT, "{}", res.raw);
    // Twice, or the other one from a page that is still open.
    for edition in [SECOND, FIRST] {
        let res = shop.choose(&question, edition).await;
        is(&res, StatusCode::CONFLICT, "sorting.outdated");
    }
    let res = shop.sorting().await;
    assert_eq!(res.body["status"], "sorting");
    assert_eq!(res.body["question"], Value::Null);
    assert_eq!(res.body["decision"]["edition"], SECOND);

    shop.rounds().await;
    assert_eq!(shop.music().len(), 3);
    assert!(!shop.incoming().exists());
    is(
        &shop.sorting().await,
        StatusCode::NOT_FOUND,
        "sorting.not_found",
    );
    let audited = "SELECT count(*) FROM audit_log WHERE action = 'sorting.choose_edition'";
    assert_eq!(shop.s.count(audited).await, 1);
}

/// Nothing of a choice is left for other files.
#[tokio::test]
async fn a_choice_ends_with_the_files_it_was_made_for() {
    // The files change before the sorter comes to it.
    let mut shop = shop(2).await;
    shop.deliver(3, right).await;
    shop.rounds().await;
    let question = shop.question().await;
    let res = shop.choose(&question, SECOND).await;
    assert_eq!(res.status, StatusCode::NO_CONTENT, "{}", res.raw);
    fs::remove_file(shop.incoming().join(right(3))).unwrap();
    shop.rounds().await;
    let again = shop.question().await;
    assert_ne!(again["id"], question["id"]);
    assert_eq!(again["changed"], true);
    assert_eq!(shop.sorting().await.body["decision"], Value::Null);
    assert_eq!(shop.music(), BTreeSet::new());

    // Started over between the choice and the work, and delivered anew.
    let res = shop.choose(&again, SECOND).await;
    assert_eq!(res.status, StatusCode::NO_CONTENT, "{}", res.raw);
    shop.start_over().await;
    is(
        &shop.sorting().await,
        StatusCode::NOT_FOUND,
        "sorting.not_found",
    );
    fs::remove_dir_all(shop.incoming()).unwrap();
    shop.deliver(3, right).await;
    assert_eq!(shop.order().await["delivery"], 2);
    assert_eq!(shop.order().await["decision"], Value::Null);
    shop.rounds().await;
    assert_eq!(shop.sorting().await.body["code"], "several_editions");
    let res = shop.choose(&again, SECOND).await;
    is(&res, StatusCode::CONFLICT, "sorting.outdated");
    assert_eq!(shop.music(), BTreeSet::new());
}

#[tokio::test]
async fn old_files_go_to_the_bin_on_the_admins_word() {
    let mut shop = shop(1).await;
    let old = shop.unknown_files();
    shop.deliver(4, right).await;
    shop.rounds().await;
    let res = shop.sorting().await;
    assert_eq!(res.body["code"], "unknown_files", "{}", res.raw);
    // The permit is between Starr and the sorter.
    assert!(!res.raw.contains("token"), "{}", res.raw);
    let question = shop.question().await;
    let offer = &question["replacement"];
    assert_eq!(offer["folder"], ALBUM);
    assert_eq!(offer["count"], 2);
    assert_eq!(offer["files"], json!(["Old 1.flac", "Old 2.flac"]));
    assert_eq!(offer["edition"]["date"], "1997-06-16");
    assert_eq!((shop.music(), shop.bin()), (old.clone(), BTreeSet::new()));

    let res = shop.replace(&question).await;
    assert_eq!(res.status, StatusCode::NO_CONTENT, "{}", res.raw);
    let res = shop.replace(&question).await;
    is(&res, StatusCode::CONFLICT, "sorting.outdated");
    shop.rounds().await;
    assert_eq!(shop.music().len(), 4);
    assert!(shop.music().is_disjoint(&old));
    let bin = shop.bin();
    assert_eq!(bin.len(), 2, "{bin:?}");
    for file in &old {
        assert!(bin.iter().any(|binned| binned.ends_with(file)), "{bin:?}");
    }
    let details: String =
        sqlx::query_scalar("SELECT details FROM audit_log WHERE action = 'sorting.replace'")
            .fetch_one(shop.s.m.env.app.state.db.pool())
            .await
            .unwrap();
    let details: Value = serde_json::from_str(&details).unwrap();
    assert_eq!(details["replaced"], json!({ "folder": ALBUM, "files": 2 }));
}

/// Between the list and the answer, or the answer and the work, a file
/// comes, goes or changes.
#[tokio::test]
async fn only_what_the_admin_saw_is_replaced() {
    let mut shop = shop(1).await;
    shop.unknown_files();
    shop.deliver(4, right).await;
    shop.rounds().await;
    let album = shop.folders.music.join(ALBUM);
    let changes: [&dyn Fn(); 3] = [
        &|| {
            fs::copy(album.join("Old 1.flac"), album.join("Old 3.flac")).unwrap();
        },
        &|| fs::remove_file(album.join("Old 1.flac")).unwrap(),
        &|| {
            let mut bytes = fs::read(album.join("Old 2.flac")).unwrap();
            bytes.push(0);
            fs::write(album.join("Old 2.flac"), bytes).unwrap();
        },
    ];
    for change in changes {
        let question = shop.question().await;
        change();
        let before = shop.music();
        let res = shop.replace(&question).await;
        assert_eq!(res.status, StatusCode::NO_CONTENT, "{}", res.raw);
        shop.rounds().await;
        assert_eq!((shop.music(), shop.bin()), (before, BTreeSet::new()));
        assert_ne!(shop.question().await["id"], question["id"]);
        assert_eq!(shop.sorting().await.body["decision"], Value::Null);
    }
    // The other side: more was delivered.
    let question = shop.question().await;
    let res = shop.replace(&question).await;
    assert_eq!(res.status, StatusCode::NO_CONTENT, "{}", res.raw);
    fs::write(shop.incoming().join("booklet.pdf"), "x").unwrap();
    let before = shop.music();
    shop.rounds().await;
    assert_eq!((shop.music(), shop.bin()), (before, BTreeSet::new()));
    assert_eq!(shop.question().await["changed"], true);
}

/// Started over between the answer and the work; the same files again.
#[tokio::test]
async fn a_permission_never_reaches_a_later_delivery() {
    let mut shop = shop(1).await;
    let old = shop.unknown_files();
    shop.deliver(4, right).await;
    shop.rounds().await;
    let question = shop.question().await;
    let res = shop.replace(&question).await;
    assert_eq!(res.status, StatusCode::NO_CONTENT, "{}", res.raw);
    shop.start_over().await;
    shop.rounds().await;
    assert_eq!((shop.music(), shop.bin()), (old.clone(), BTreeSet::new()));
    // The very same files, mark and all, are reported again.
    let delivered = json!({ "status": "delivered" });
    shop.s
        .reported(&shop.adapter, shop.order, delivered, "open")
        .await;
    shop.rounds().await;
    assert_eq!((shop.music(), shop.bin()), (old, BTreeSet::new()));
    assert_eq!(shop.sorting().await.body["status"], "unclear");
    let res = shop.replace(&question).await;
    is(&res, StatusCode::CONFLICT, "sorting.outdated");
}

fn asks(basis: &str) -> Value {
    json!({ "basis": basis, "changed": false,
        "candidates": [{ "edition": FIRST, "tracks": 4, "fit": 3, "reason": "several_editions",
            "missing": { "count": 1, "first": ["1-4 x"] }, "left": { "count": 0, "first": [] } }],
        "replacement": { "token": "permit", "edition": FIRST, "folder": "a/b", "files": ["c"] } })
}

/// The numbers alone, as a sorter that is slow, or restored, sends them.
#[tokio::test]
async fn a_report_on_an_earlier_delivery_or_without_the_answer_is_refused() {
    let shop = shop(1).await;
    shop.deliver(4, right).await;
    assert_eq!(shop.order().await["delivery"], 1);
    let unclear = |delivery: i64| {
        json!({ "status": "unclear", "code": "several_editions", "delivery": delivery,
                "findings": asks("one") })
    };
    shop.takes(unclear(1), "open").await;
    let question = shop.question().await;
    // The same again, after a restart: the admin may be reading it.
    let mut same = unclear(1);
    same["findings"]["changed"] = json!(true);
    shop.takes(same, "open").await;
    assert_eq!(shop.question().await["id"], question["id"]);
    // A take-over that was late on its way hides no question.
    let path = format!("{WANTED}/{}/status", shop.order);
    let late = post(&path, json!({ "status": "sorting" }));
    let res = shop.s.send(as_service(late, &shop.key)).await;
    assert_eq!(res.body["order"], "withdrawn", "{}", res.raw);
    assert_eq!(shop.question().await["id"], question["id"]);
    let late = json!({ "status": "sorting", "delivery": 1 });
    shop.takes(late, "open").await;
    assert_eq!(shop.question().await["id"], question["id"]);
    let res = shop.replace(&question).await;
    assert_eq!(res.status, StatusCode::NO_CONTENT, "{}", res.raw);
    let order = shop.order().await;
    let id = question["id"].clone();
    assert_eq!(
        order["decision"],
        json!({ "id": id, "basis": "one", "edition": null, "replace": "permit" })
    );
    // From before the answer.
    let late = json!({ "status": "unclear", "code": "several_editions", "delivery": 1,
                       "decision": "older", "findings": asks("one") });
    shop.takes(late, "withdrawn").await;
    assert_eq!(shop.order().await["decision"]["replace"], "permit");
    // The sorter answers it: the permit is used up.
    let mut again = unclear(1);
    again["decision"] = id.clone();
    shop.takes(again.clone(), "open").await;
    assert_eq!(shop.order().await["decision"]["replace"], Value::Null);
    assert_ne!(shop.question().await["id"], id);

    shop.start_over().await;
    let delivered = json!({ "status": "delivered" });
    shop.s
        .reported(&shop.adapter, shop.order, delivered, "open")
        .await;
    for status in ["sorting", "sorted", "unclear", "rejected", "returned"] {
        let mut late = json!({ "status": status, "delivery": 1, "decision": id });
        if !["sorting", "sorted"].contains(&status) {
            late["code"] = json!("incomplete");
        }
        shop.takes(late, "withdrawn").await;
    }
    assert_eq!(shop.order().await["status"], "delivered");
    shop.takes(json!({ "status": "sorted", "delivery": 2 }), "open")
        .await;
    // Done is done.
    shop.takes(json!({ "status": "sorting", "delivery": 2 }), "withdrawn")
        .await;
}

#[tokio::test]
async fn only_the_sorter_sees_and_says_any_of_it() {
    const INVALID: &str = "acquisition.report_invalid";
    let shop = shop(1).await;
    let page = shop.s.wanted(&shop.adapter, None).await;
    let order = page["orders"][0].as_object().unwrap();
    assert!(!order.contains_key("delivery") && !order.contains_key("decision"));
    for (field, value) in [
        ("delivery", json!(1)),
        ("decision", json!("x")),
        ("findings", asks("x")),
    ] {
        let mut body = json!({ "status": "failed" });
        body[field] = value;
        let res = shop.s.report(&shop.adapter, shop.order, body).await;
        is(&res, StatusCode::UNPROCESSABLE_ENTITY, INVALID);
    }
    let path = format!("{WANTED}/{}/cover", shop.order);
    let res = shop.s.send(as_service(get(&path), &shop.adapter)).await;
    is(&res, StatusCode::FORBIDDEN, "auth.forbidden");

    // An older sorter does not say which files it means.
    shop.deliver(4, right).await;
    let path = format!("{WANTED}/{}/status", shop.order);
    let old = post(&path, json!({ "status": "sorted" }));
    let res = shop.s.send(as_service(old, &shop.key)).await;
    is(&res, StatusCode::UNPROCESSABLE_ENTITY, INVALID);
    let mut odd = asks("x");
    odd["replacement"]["files"] = json!(["a\nb"]);
    let mut many = asks("x");
    many["candidates"] = vec![many["candidates"][0].clone(); 11].into();
    for findings in [odd, many] {
        let body = json!({ "status": "unclear", "code": "no_editions", "findings": findings });
        is(
            &shop.report(body).await,
            StatusCode::UNPROCESSABLE_ENTITY,
            INVALID,
        );
    }
    let body = json!({ "status": "rejected", "code": "no_files", "findings": asks("x") });
    is(
        &shop.report(body).await,
        StatusCode::UNPROCESSABLE_ENTITY,
        INVALID,
    );
    // All old files of a large album fit in.
    let mut large = asks("x");
    large["replacement"]["files"] = vec!["n".repeat(100); 1000].into();
    let body = json!({ "status": "unclear", "code": "unknown_files", "findings": large });
    shop.takes(body, "open").await;
    let body = json!({ "status": "unclear", "message": "x".repeat(300_000) });
    let res = shop.report(body).await;
    assert_eq!(res.status, StatusCode::PAYLOAD_TOO_LARGE, "{}", res.raw);
}

#[tokio::test]
async fn an_album_gets_its_cover_from_starr() {
    use starr_adapter_musicbrainz::covers::CoverArchive;
    use starr_adapter_tmdb::images::ImageCdn;
    use starr_server::{ImageProxy, app};
    use starr_worker::image_cache::ImageCache;

    let mut shop = shop(1).await;
    let caa = MockServer::start().await;
    let path = format!("/release-group/{OK_COMPUTER}/front-1200");
    let jpeg = [&[0xff, 0xd8, 0xff, 0xe0][..], &[0; 100]].concat();
    wiremock::Mock::given(wiremock::matchers::path(path.as_str()))
        .respond_with(
            wiremock::ResponseTemplate::new(200)
                .insert_header("content-type", "image/jpeg")
                .set_body_bytes(jpeg.clone()),
        )
        .mount(&caa)
        .await;
    let images = common::services::KeyDir::new();
    let nowhere = url::Url::parse("http://127.0.0.1:9/").unwrap();
    let proxy = ImageProxy::new(
        ImageCdn::with_base(nowhere).unwrap(),
        CoverArchive::with_base(url::Url::parse(&caa.uri()).unwrap(), 100).unwrap(),
        ImageCache::new(images.0.clone()),
    );
    let app_of = &mut shop.s.m.env.app;
    app_of.state = app_of.state.clone().with_images(proxy);
    app_of.router = app(app_of.state.clone());

    let path = format!("{WANTED}/{}/cover", shop.order);
    // Not with the sorter yet.
    let res = shop.s.send(as_service(get(&path), &shop.key)).await;
    is(&res, StatusCode::NOT_FOUND, "acquisition.order_not_found");
    shop.deliver(4, right).await;
    let res = shop.s.send(as_service(get(&path), &shop.key)).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    assert_eq!(res.headers["content-type"], "image/jpeg");
    assert_eq!(res.headers["content-length"], jpeg.len().to_string());
    let other = format!("{WANTED}/4711/cover");
    let res = shop.s.send(as_service(get(&other), &shop.key)).await;
    is(&res, StatusCode::NOT_FOUND, "acquisition.order_not_found");
}
