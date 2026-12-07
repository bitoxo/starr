//! Audiobookshelf as the consume service of podcasts and audiobooks: its
//! check names a key that is not good enough and old versions, its
//! libraries map by media type only, its items arrive by `inventory.sync`,
//! and nothing is ever written to it.
use super::common::services::{Env, env};
use super::common::{Req, get, post};
use axum::http::{Method, StatusCode};
use serde_json::{Value, json};
use wiremock::matchers::{any, header, method, path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

const KEY: &str = "abs-categories-key-0123456789";

fn fixture(name: &str) -> Value {
    let text = std::fs::read_to_string(format!(
        "{}/../adapters/audiobookshelf/fixtures/2.38.0/recorded/{name}.json",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap();
    serde_json::from_str(&text).unwrap()
}

/// An Audiobookshelf answering `GET`s as recorded, at `version`, with the
/// key user's `me`.
async fn fake_abs(version: &str, me: Value) -> MockServer {
    let server = MockServer::start().await;
    let mut status = fixture("status");
    status["serverVersion"] = json!(version);
    Mock::given(method("GET"))
        .and(path("/status"))
        .respond_with(ResponseTemplate::new(200).set_body_json(status))
        .mount(&server)
        .await;
    let bearer = format!("Bearer {KEY}");
    for (route, body) in [("/api/me", me), ("/api/libraries", fixture("libraries"))] {
        Mock::given(method("GET"))
            .and(path(route))
            .and(header("authorization", bearer.as_str()))
            .respond_with(ResponseTemplate::new(200).set_body_json(body))
            .mount(&server)
            .await;
    }
    for library in fixture("libraries")["libraries"].as_array().unwrap() {
        let name = if library["mediaType"] == "podcast" {
            "podcasts"
        } else {
            "books"
        };
        let mut all = fixture(&format!("items_{name}_page0"));
        let more = fixture(&format!("items_{name}_page1"))["results"].clone();
        all["results"]
            .as_array_mut()
            .unwrap()
            .extend(more.as_array().unwrap().iter().cloned());
        Mock::given(method("GET"))
            .and(path(format!(
                "/api/libraries/{}/items",
                library["id"].as_str().unwrap()
            )))
            .and(query_param("page", "0"))
            .and(header("authorization", bearer.as_str()))
            .respond_with(ResponseTemplate::new(200).set_body_json(all))
            .mount(&server)
            .await;
    }
    Mock::given(any())
        .respond_with(ResponseTemplate::new(401))
        .mount(&server)
        .await;
    server
}

fn library_id(media_type: &str) -> String {
    fixture("libraries")["libraries"]
        .as_array()
        .unwrap()
        .iter()
        .find(|l| l["mediaType"] == media_type)
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned()
}

async fn add_abs(env: &Env, server: &MockServer) -> i64 {
    let res = env
        .send(post(
            "/api/v1/services",
            json!({
                "adapterType": "audiobookshelf",
                "name": format!("Audiobookshelf {}", server.address().port()),
                "baseUrl": server.uri(),
                "publicUrl": "https://listen.example.com",
                "apiKey": KEY,
            }),
        ))
        .await;
    assert_eq!(res.status, StatusCode::ACCEPTED, "{}", res.raw);
    env.drain().await;
    res.body["service"]["id"].as_i64().unwrap()
}

async fn service(env: &Env, id: i64) -> Value {
    let res = env.send(get(&format!("/api/v1/services/{id}"))).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    res.body
}

#[tokio::test]
async fn the_check_names_keys_that_are_not_good_enough_and_old_versions() {
    let env = env().await;
    let ok = fake_abs("2.38.0", fixture("me_admin")).await;
    let id = add_abs(&env, &ok).await;
    let s = service(&env, id).await;
    assert_eq!(s["lastError"], Value::Null, "{s}");
    assert_eq!(s["detectedVersion"], "2.38.0.0");
    assert_eq!(s["capabilities"], json!(["libraries"]));
    assert_eq!(s["notices"], json!([]));

    let old = fake_abs("2.37.2", fixture("me_admin")).await;
    let id = add_abs(&env, &old).await;
    let s = service(&env, id).await;
    assert_eq!(s["lastError"], Value::Null, "{s}");
    assert_eq!(s["notices"], json!(["audiobookshelf_access_fixes"]));

    let restricted = fake_abs("2.37.2", fixture("me_restricted_admin")).await;
    let id = add_abs(&env, &restricted).await;
    let s = service(&env, id).await;
    assert_eq!(s["lastError"], "key_rights_missing", "{s}");
    // The version is known all the same, and so is its notice.
    assert_eq!(s["notices"], json!(["audiobookshelf_access_fixes"]));

    let user = fake_abs("2.38.0", fixture("me_user")).await;
    let id = add_abs(&env, &user).await;
    assert_eq!(service(&env, id).await["lastError"], "key_not_admin");

    let types = env.send(get("/api/v1/service-types")).await;
    let abs = types
        .body
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["typeId"] == "audiobookshelf")
        .unwrap()
        .clone();
    assert_eq!(abs["categories"], json!(["podcasts", "audiobooks"]));
    assert_eq!(abs["minVersion"], "2.26.0.0");
    assert_eq!(abs["credential"], "api_key");
}

#[tokio::test]
async fn libraries_map_by_media_type_and_their_items_are_synced() {
    let env = env().await;
    let server = fake_abs("2.38.0", fixture("me_admin")).await;
    let id = add_abs(&env, &server).await;
    let mut roles = json!({});
    for category in ["podcasts", "audiobooks"] {
        let res = env
            .send(Req::new(
                Method::PATCH,
                &format!("/api/v1/categories/{category}"),
                Some(json!({ "enabled": true })),
            ))
            .await;
        assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
        let res = env
            .send(post(
                &format!("/api/v1/categories/{category}/roles"),
                json!({ "kind": "consume", "serviceId": id }),
            ))
            .await;
        assert_eq!(res.status, StatusCode::CREATED, "{}", res.raw);
        roles[category] = res.body["consumers"][0]["id"].clone();
    }
    // Adding the roles queued a library sync: the libraries are listed.
    env.drain().await;
    let res = env
        .send(get(&format!("/api/v1/services/{id}/libraries")))
        .await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    assert_eq!(res.body["complete"], true);
    let listed: Vec<_> = res.body["libraries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|l| (l["name"].as_str().unwrap(), l["content"].as_str().unwrap()))
        .collect();
    assert_eq!(listed, [("Audiobooks", "books"), ("Podcasts", "podcasts")]);

    let map = |category: &'static str, ids: Vec<String>| {
        let role = roles[category].clone();
        let env = &env;
        async move {
            env.send(Req::new(
                Method::PUT,
                &format!("/api/v1/categories/{category}/roles/{role}/libraries"),
                Some(json!({ "libraryIds": ids })),
            ))
            .await
        }
    };
    let (podcasts, books) = (library_id("podcast"), library_id("book"));
    for (category, wrong) in [("podcasts", &books), ("audiobooks", &podcasts)] {
        let res = map(category, vec![wrong.clone()]).await;
        assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", res.raw);
        assert_eq!(res.code(), "categories.library_type_mismatch");
    }
    let res = map("podcasts", vec![podcasts.clone()]).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    let res = map("audiobooks", vec![books.clone()]).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    assert_eq!(
        res.body["consumers"][0]["libraries"],
        json!([{ "id": books, "name": "Audiobooks" }])
    );
    env.drain().await;
    let res = env.send(get("/api/v1/libraries/unmapped")).await;
    assert_eq!(res.body, json!([]), "{}", res.raw);

    // Read only: nothing but GETs, never the key in a URL.
    for request in server.received_requests().await.unwrap() {
        assert_eq!(request.method.as_str(), "GET", "{}", request.url);
        assert!(!request.url.as_str().contains(KEY));
    }
}
