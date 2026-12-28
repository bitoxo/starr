//! What a service calls and what Starr answers, from the file that
//! examples/adapter/check.py is tested with too. That program plays Starr for
//! people who write an adapter: when the answers here change, it has to
//! follow.

use std::collections::{BTreeSet, HashMap};

use super::interface::{as_service, setup};
use super::*;
use crate::common::Req;
use axum::http::Method;
use http_body_util::BodyExt;
use starr_core::service_report::ReportStatus;
use starr_server::auth::service_key::ENDPOINTS;
use tower::ServiceExt;
use wiremock::matchers::{path, query_param};
use wiremock::{Mock, ResponseTemplate};

const EXCHANGES: &str = include_str!("../../../../examples/adapter/exchanges.json");
const API: &str = "/api/v1/acquisition";

/// The edition check.py makes up for an album.
async fn one_edition(s: &Setup) {
    let credit = json!([{ "name": "Radiohead", "joinphrase": "",
        "artist": { "id": "00000000-0000-4000-b000-000000000001", "name": "Radiohead" } }]);
    let track = json!({ "id": "00000000-0000-4000-8000-000000000001", "position": 1,
        "title": "Track 1", "length": 200_000, "artist-credit": credit,
        "recording": { "id": "00000000-0000-4000-9000-000000000001" } });
    let release = json!({ "id": "00000000-0000-4000-a000-000000000001", "title": "OK Computer",
        "status": "Official", "date": "1997-05-21", "country": "XW",
        "release-group": { "id": OK_COMPUTER, "artist-credit": credit },
        "media": [{ "position": 1, "format": "CD", "tracks": [track] }] });
    Mock::given(path("/ws/2/release"))
        .and(query_param("release-group", OK_COMPUTER))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "release-count": 1, "release-offset": 0, "releases": [release] })))
        .with_priority(1)
        .mount(&s.m.mb)
        .await;
}

/// A body that no client of ours would send.
async fn send_raw(s: &Setup, target: &str, key: &str, kind: &str, body: String) -> TestResponse {
    let request = axum::http::Request::post(target)
        .header("authorization", format!("Bearer {key}"))
        .header("content-type", kind)
        .body(axum::body::Body::from(body))
        .unwrap();
    let res = s.m.env.app.router.clone().oneshot(request).await.unwrap();
    let (status, headers) = (res.status(), res.headers().clone());
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    let raw = String::from_utf8_lossy(&bytes).into_owned();
    TestResponse {
        status,
        headers,
        body: serde_json::from_str(&raw).unwrap(),
        raw,
    }
}

/// `expected` with its `<names>`; one that is new takes its value from `got`.
fn fill(expected: &Value, got: &Value, known: &mut HashMap<String, Value>) -> Value {
    match expected {
        Value::Object(fields) => fields
            .iter()
            .map(|(name, value)| (name.clone(), fill(value, &got[name], known)))
            .collect(),
        Value::Array(items) => items
            .iter()
            .enumerate()
            .map(|(i, item)| fill(item, &got[i], known))
            .collect(),
        Value::String(name) if name.starts_with('<') => {
            if name.starts_with("<next") {
                assert!(got.is_string(), "{name}: {got}");
            } else {
                assert!(got.is_i64(), "{name}: {got}");
            }
            known
                .entry(name.clone())
                .or_insert_with(|| got.clone())
                .clone()
        }
        other => other.clone(),
    }
}

#[tokio::test]
async fn the_server_answers_as_the_check_program_for_adapters_does() {
    let kit: Value = serde_json::from_str(EXCHANGES).unwrap();
    let s = setup().await;
    one_edition(&s).await;
    let (service, key) = s.new_service("Checked", "adapter").await;
    let mut known: HashMap<String, Value> = HashMap::new();
    let (mut called, mut reported) = (BTreeSet::new(), BTreeSet::new());
    for step in kit["steps"].as_array().unwrap() {
        if let Some(does) = step["admin"].as_str() {
            let (what, name) = does.rsplit_once(' ').unwrap_or((does, ""));
            let album = &kit["albums"][name];
            match what {
                "want" => {
                    let release_group = album["releaseGroup"].as_str().unwrap();
                    s.listed(&s.noah, release_group).await;
                }
                "wrong album" => {
                    let id = &known[&format!("<{name}>")];
                    let path = format!("/api/v1/admin/acquisitions/{id}/wrong-album");
                    let res = s.admin(post(&path, json!({}))).await;
                    assert_eq!(res.status, StatusCode::NO_CONTENT, "{}", res.raw);
                }
                "arrived" => {
                    let res = s.mark(album["title"].as_str().unwrap()).await;
                    assert_eq!(res.status, StatusCode::NO_CONTENT, "{}", res.raw);
                }
                "pause" | "resume" => {
                    s.change(service, json!({ "paused": what == "pause" }))
                        .await;
                }
                "minute" => s.m.env.app.clock.advance(chrono::TimeDelta::minutes(1)),
                _ => panic!("unknown step: {does}"),
            }
            continue;
        }
        let (method, target) = step["call"].as_str().unwrap().split_once(' ').unwrap();
        let mut target = target.to_owned();
        for (name, value) in &known {
            let value = value
                .as_str()
                .map_or_else(|| value.to_string(), str::to_owned);
            target = target.replace(name, &value);
        }
        let method = Method::from_bytes(method.as_bytes()).unwrap();
        let key = step["key"].as_str().unwrap_or(&key);
        for _ in 0..step["times"].as_u64().unwrap_or(1) {
            let target = format!("{API}{target}");
            let res = if let Some(raw) = step["raw"].as_str() {
                let body = raw.replace("<17000 bytes>", &"x".repeat(17_000));
                send_raw(&s, &target, key, step["type"].as_str().unwrap(), body).await
            } else {
                let body = step.get("body").cloned();
                s.send(as_service(Req::new(method.clone(), &target, body), key))
                    .await
            };
            assert_eq!(
                res.status.as_u16(),
                step["status"],
                "{step}\nanswer: {}",
                res.raw
            );
            if res.status == StatusCode::TOO_MANY_REQUESTS {
                let wait: u32 = res.headers["retry-after"]
                    .to_str()
                    .unwrap()
                    .parse()
                    .unwrap();
                assert!((1..=60).contains(&wait));
            }
            if let Some(answer) = step.get("answer") {
                assert_eq!(res.body, fill(answer, &res.body, &mut known), "{step}");
            }
        }
        called.insert(step["call"].as_str().unwrap().replace("<one>", "{id}"));
        reported.extend(step["body"]["status"].as_str());
    }

    // What is new in the interface has to come into the file.
    for (method, path) in ENDPOINTS {
        let call = format!("{method} {}", path.strip_prefix(API).unwrap());
        assert!(called.contains(&call), "{call} is not in exchanges.json");
    }
    for status in ReportStatus::ALL {
        let status = status.as_str();
        assert!(
            reported.contains(status),
            "{status} is not in exchanges.json"
        );
    }
}
