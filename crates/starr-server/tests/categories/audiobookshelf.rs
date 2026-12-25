//! Audiobookshelf as the consume service of podcasts and audiobooks: its
//! check names a key that is not good enough and old versions, its
//! libraries map by media type only, its items arrive by `inventory.sync`,
//! its accounts are read into the matrix and go live like those of the other
//! media servers, unless the key cannot see or manage everything.
use super::common::media::member;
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
    for (route, body) in [
        ("/api/me", me),
        ("/api/libraries", fixture("libraries")),
        ("/api/users", fixture("users")),
    ] {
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
    // Requests: the podcast source.
    assert_eq!(
        s["capabilities"],
        json!(["libraries", "accounts", "requests"])
    );
    // Account writes, plan only until an admin goes live.
    assert_eq!(s["writes"]["kind"], "accounts", "{s}");
    assert_eq!(s["writes"]["state"], "planOnly", "{s}");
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
    // With accounts, the account scan lists the libraries (as for
    // Jellyfin, Emby and Navidrome).
    env.send(post("/api/v1/jobs/accounts.scan/trigger", json!({})))
        .await;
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

fn podcasts_entitlement() -> Value {
    json!([{ "category": "podcasts", "enabled": true, "requestMode": "approval" }])
}

fn recorded_id(name: &str) -> String {
    fixture("users")["users"]
        .as_array()
        .unwrap()
        .iter()
        .find(|u| u["username"] == name)
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned()
}

/// The recorded users (root, the key's admin `starr`, a second admin,
/// `ALICE`, `Bob` and `bob`, a guest, an inactive user, one limited to a
/// library) in the inventory and the matrix; two members, `alice` and
/// `bob`. Decisions are kept, the plan goes live; nothing is written until a
/// member's password arrives.
#[tokio::test]
#[allow(clippy::too_many_lines)] // one story through inventory, matrix and plan
async fn accounts_are_read_into_the_matrix_and_go_live() {
    let mut env = env().await;
    let server = fake_abs("2.38.0", fixture("me_starr")).await;
    let id = add_abs(&env, &server).await;
    let res = env
        .send(Req::new(
            Method::PATCH,
            "/api/v1/categories/podcasts",
            Some(json!({ "enabled": true })),
        ))
        .await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    // Members from before Audiobookshelf had accounts: undecided there.
    let alice = member(&env, "alice", podcasts_entitlement()).await;
    let bob = member(&env, "bob", podcasts_entitlement()).await;
    let res = env
        .send(post(
            "/api/v1/categories/podcasts/roles",
            json!({ "kind": "consume", "serviceId": id }),
        ))
        .await;
    assert_eq!(res.status, StatusCode::CREATED, "{}", res.raw);
    let role = res.body["consumers"][0]["id"].clone();
    env.send(post("/api/v1/jobs/accounts.scan/trigger", json!({})))
        .await;
    env.drain().await;
    let res = env
        .send(Req::new(
            Method::PUT,
            &format!("/api/v1/categories/podcasts/roles/{role}/libraries"),
            Some(json!({ "libraryIds": [library_id("podcast")] })),
        ))
        .await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    env.drain().await;

    let inventory = env
        .send(get(&format!("/api/v1/services/{id}/accounts")))
        .await;
    assert_eq!(inventory.status, StatusCode::OK, "{}", inventory.raw);
    assert_eq!(inventory.body["scanComplete"], true, "{}", inventory.raw);
    let accounts = inventory.body["accounts"].as_array().unwrap();
    assert_eq!(accounts.len(), 9);
    let account = |name: &str| {
        accounts
            .iter()
            .find(|a| a["username"] == name)
            .unwrap()
            .clone()
    };
    let starr = account("starr");
    assert_eq!(
        (&starr["privileged"], &starr["serviceUser"]),
        (&json!(true), &json!(true))
    );
    for name in ["root", "operator"] {
        let a = account(name);
        assert_eq!(a["privileged"], true, "{name}");
        assert_eq!(a["serviceUser"], false, "{name}");
        assert_eq!(a["suggestedMember"], Value::Null, "{name}");
    }
    assert_eq!(account("carol")["enabled"], false);
    assert_eq!(
        account("dave")["libraryIds"],
        json!(["a83fd11b-43fc-4633-87de-60a755633ebf"])
    );
    // `ALICE` matches the member `alice` (login ignores case) ...
    assert_eq!(account("ALICE")["suggestedMember"]["id"], alice.id);
    // ... `Bob` and `bob` are ambiguous: no suggestion for either.
    for name in ["Bob", "bob"] {
        assert_eq!(account(name)["suggestedMember"], Value::Null, "{name}");
    }
    // No token in what Starr shows.
    assert!(!inventory.raw.contains("token"), "{}", inventory.raw);

    let matrix = env.send(get("/api/v1/accounts/matrix")).await;
    assert_eq!(matrix.status, StatusCode::OK, "{}", matrix.raw);
    let column = &matrix.body["services"][0];
    assert_eq!(column["adapterType"], "audiobookshelf");
    assert!(column.get("readOnly").is_none(), "{}", matrix.raw);
    let cell = |who: i64| {
        matrix.body["members"]
            .as_array()
            .unwrap()
            .iter()
            .find(|m| m["id"] == who)
            .unwrap()["cells"][0]
            .clone()
    };
    assert_eq!(
        cell(alice.id)["suggestion"]["remoteId"],
        recorded_id("ALICE"),
        "{}",
        matrix.raw
    );
    assert_eq!(cell(bob.id)["suggestion"], Value::Null, "{}", matrix.raw);

    // Decisions are Starr-side and allowed: `alice` decided "create" meets
    // the name taken by `ALICE`, never a twin.
    let res = env
        .send(Req::new(
            Method::PUT,
            &format!("/api/v1/members/{}/service-accounts/{id}", alice.id),
            Some(json!({ "decision": "create" })),
        ))
        .await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    assert_eq!(res.body["state"], "nameTaken", "{}", res.raw);
    // The privileged service user cannot be adopted.
    env.elevate().await;
    let res = env
        .send(Req::new(
            Method::PUT,
            &format!("/api/v1/members/{}/service-accounts/{id}", bob.id),
            Some(json!({ "decision": "linked", "remoteId": recorded_id("starr") })),
        ))
        .await;
    assert_eq!(res.code(), "accounts.privileged", "{}", res.raw);

    // `bob` gets a new account (created with his password).
    let res = env
        .send(Req::new(
            Method::PUT,
            &format!("/api/v1/members/{}/service-accounts/{id}", bob.id),
            Some(json!({ "decision": "create" })),
        ))
        .await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    env.drain().await;

    // Account writes like any media server: probe (plan only), then live.
    assert_eq!(service(&env, id).await["writes"]["kind"], "accounts");
    env.enable_totp().await;
    env.elevate().await;
    let plan = env
        .send(get(&format!("/api/v1/services/{id}/account-plan")))
        .await;
    assert_eq!(plan.status, StatusCode::OK, "{}", plan.raw);
    assert!(plan.body.get("readOnly").is_none(), "{}", plan.raw);
    assert_eq!(plan.body["writes"]["mode"], "planOnly");
    let res = env
        .send(post(
            &format!("/api/v1/services/{id}/account-plan/confirm"),
            json!({ "fingerprint": plan.body["fingerprint"] }),
        ))
        .await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    assert_eq!(res.body["writes"]["mode"], "live", "{}", res.raw);
    env.drain().await;
    // Members see Audiobookshelf in My services like the other servers.
    let mine = get("/api/v1/me/services")
        .cookie(&bob.cookie)
        .send(&env.app)
        .await;
    assert_eq!(mine.status, StatusCode::OK, "{}", mine.raw);
    let listed = mine.body["services"].as_array().unwrap();
    assert_eq!(listed.len(), 1, "{}", mine.raw);
    assert_eq!(listed[0]["serviceId"], id, "{}", mine.raw);

    for request in server.received_requests().await.unwrap() {
        assert_eq!(request.method.as_str(), "GET", "{}", request.url);
        assert!(!request.url.as_str().contains(KEY));
    }
}

/// A key whose user is no admin, or an admin that cannot see every library,
/// tag and explicit item: the check says so, and going live is refused
/// with the reason (listings would look complete while they are not).
#[tokio::test]
async fn a_key_that_is_not_good_enough_never_goes_live() {
    for (me, code) in [
        ("me_restricted_admin", "accounts.key_rights_missing"),
        ("me_user", "accounts.key_not_admin"),
    ] {
        let mut env = env().await;
        let server = fake_abs("2.38.0", fixture(me)).await;
        let id = add_abs(&env, &server).await;
        let res = env
            .send(Req::new(
                Method::PATCH,
                "/api/v1/categories/podcasts",
                Some(json!({ "enabled": true })),
            ))
            .await;
        assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
        let res = env
            .send(post(
                "/api/v1/categories/podcasts/roles",
                json!({ "kind": "consume", "serviceId": id }),
            ))
            .await;
        assert_eq!(res.status, StatusCode::CREATED, "{}", res.raw);
        env.send(post("/api/v1/jobs/accounts.scan/trigger", json!({})))
            .await;
        env.drain().await;
        env.enable_totp().await;
        env.elevate().await;
        let plan = env
            .send(get(&format!("/api/v1/services/{id}/account-plan")))
            .await;
        assert_eq!(plan.status, StatusCode::OK, "{}", plan.raw);
        let res = env
            .send(post(
                &format!("/api/v1/services/{id}/account-plan/confirm"),
                json!({ "fingerprint": plan.body["fingerprint"] }),
            ))
            .await;
        assert_eq!(
            res.status,
            StatusCode::UNPROCESSABLE_ENTITY,
            "{me}: {}",
            res.raw
        );
        assert_eq!(res.code(), code, "{me}");
        // An outage afterwards does not make the key good.
        sqlx::query("UPDATE service_instance SET last_error = 'transient' WHERE id = ?")
            .bind(id)
            .execute(env.app.state.db.pool())
            .await
            .unwrap();
        let res = env
            .send(post(
                &format!("/api/v1/services/{id}/account-plan/confirm"),
                json!({ "fingerprint": plan.body["fingerprint"] }),
            ))
            .await;
        assert_eq!(res.code(), "accounts.key_not_checked", "{me}");
        let plan = env
            .send(get(&format!("/api/v1/services/{id}/account-plan")))
            .await;
        assert_eq!(plan.body["writes"]["mode"], "planOnly", "{me}");
        for request in server.received_requests().await.unwrap() {
            assert_eq!(request.method.as_str(), "GET", "{}", request.url);
        }
    }
}

fn put(path: &str, body: Value) -> Req {
    Req::new(Method::PUT, path, Some(body))
}

#[tokio::test]
async fn audiobookshelf_becomes_the_podcast_source_with_library_and_folder() {
    let env = env().await;
    let server = fake_abs("2.38.0", fixture("me_admin")).await;
    let id = add_abs(&env, &server).await;
    // Its writes stay the account writes: a pause holds both.
    assert_eq!(service(&env, id).await["writes"]["kind"], "accounts");
    let categories = env.send(get("/api/v1/categories")).await;
    let podcasts = categories
        .body
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["category"] == "podcasts")
        .unwrap()
        .clone();
    assert_eq!(podcasts["sourceFlow"], true, "{podcasts}");
    assert_eq!(podcasts["requestFlow"], true, "{podcasts}");

    // The same instance consumes and is the source.
    let res = env
        .send(post(
            "/api/v1/categories/podcasts/roles",
            json!({ "kind": "consume", "serviceId": id }),
        ))
        .await;
    assert_eq!(res.status, StatusCode::CREATED, "{}", res.raw);
    let res = env
        .send(put(
            "/api/v1/categories/podcasts/source",
            json!({ "serviceId": id }),
        ))
        .await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    assert_eq!(res.body["source"]["adapterType"], "audiobookshelf");
    // Audiobooks have no source (yet).
    let res = env
        .send(put(
            "/api/v1/categories/audiobooks/source",
            json!({ "serviceId": id }),
        ))
        .await;
    assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", res.raw);
    env.drain().await;

    let lists = env
        .send(get(&format!("/api/v1/services/{id}/source-lists")))
        .await;
    assert_eq!(lists.status, StatusCode::OK, "{}", lists.raw);
    let podcast_library = library_id("podcast");
    assert_eq!(
        lists.body["libraries"],
        json!([{
            "id": podcast_library,
            "name": "Podcasts",
            "folders": [{ "id": "675ab2a9-85bd-432e-8797-58e9941a8178", "path": "/podcasts" }],
        }]),
        "{}",
        lists.raw
    );
    assert_eq!(lists.body["qualityProfiles"], json!([]));

    let settings = |body: Value| env.send(put("/api/v1/categories/podcasts/source/settings", body));
    // A book library is no podcast library.
    let res = settings(json!({ "libraryId": library_id("book") })).await;
    assert_eq!(res.code(), "validation.source_library");
    // A folder of no (or another) library.
    let res = settings(json!({ "folderId": "675ab2a9-85bd-432e-8797-58e9941a8178" })).await;
    assert_eq!(res.code(), "validation.source_folder");
    let res = settings(json!({
        "libraryId": podcast_library,
        "folderId": "f865ac7c-382b-485a-a1c8-426ce7ba72b5",
    }))
    .await;
    assert_eq!(res.code(), "validation.source_folder");
    // Audiobookshelf has no quality profiles.
    let res = settings(json!({ "qualityProfileId": 1 })).await;
    assert_eq!(res.code(), "validation.quality_profile");
    let res = settings(json!({
        "libraryId": podcast_library,
        "folderId": "675ab2a9-85bd-432e-8797-58e9941a8178",
    }))
    .await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    assert_eq!(
        res.body["source"]["settings"]["libraryId"], podcast_library,
        "{}",
        res.raw
    );
    assert_eq!(
        res.body["source"]["settings"]["folderId"],
        "675ab2a9-85bd-432e-8797-58e9941a8178"
    );
    // With library and folder picked, podcast requests are ready.
    assert_eq!(res.body["requestFlow"], true);
    assert_eq!(res.body["requestsReady"], true, "{}", res.raw);

    // None of this wrote to Audiobookshelf.
    let writes: Vec<String> = server
        .received_requests()
        .await
        .unwrap()
        .into_iter()
        .filter(|r| r.method.as_str() != "GET")
        .map(|r| format!("{} {}", r.method, r.url.path()))
        .collect();
    assert_eq!(writes, Vec::<String>::new());
}

#[tokio::test]
async fn libraries_and_folders_are_for_podcast_sources_only() {
    let env = env().await;
    let server = super::common::services::fake_radarr().await;
    let res = env
        .create("Radarr", &server.uri(), super::common::services::API_KEY)
        .await;
    assert_eq!(res.status, StatusCode::ACCEPTED, "{}", res.raw);
    let id = res.body["service"]["id"].as_i64().unwrap();
    env.drain().await;
    let res = env
        .send(put(
            "/api/v1/categories/movies/source",
            json!({ "serviceId": id }),
        ))
        .await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    for body in [json!({ "libraryId": "x" }), json!({ "folderId": "y" })] {
        let res = env
            .send(put("/api/v1/categories/movies/source/settings", body))
            .await;
        assert_eq!(res.code(), "validation.source_library_not_offered");
    }
}
