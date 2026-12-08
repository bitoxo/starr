//! A stateful fake Audiobookshelf for account reads and writes, seeded from
//! the Audiobookshelf adapter's **recorded** fixtures (a user listing and a
//! library listing of 2.38.0). It behaves like Audiobookshelf 2.38.0 where
//! Starr depends on it (`docs/concept/capabilities.md`, "Audiobookshelf",
//! verified in a disposable container; `UserController` read in source):
//! - `GET /status` answers without credentials (2.38.0); every other
//!   request needs `Authorization: Bearer <key>`; the key acts as one user
//!   (Starr's admin), `GET /api/me` answers it;
//! - `GET /api/users` answers `{users: [...]}`, `GET /api/users/{id}` one
//!   user (404 `Not Found`); every user object carries a legacy token;
//! - `POST /api/users` needs a username and a non-empty password (400),
//!   refuses an **exactly** equal name (400 `Username already taken`) but
//!   creates case variants (`ALICE` next to `alice`); `isActive` defaults
//!   to false; permissions are the type's defaults with the body's
//!   booleans over them; `librariesAccessible` is taken top-level or inside
//!   `permissions`, unknown IDs accepted. A concurrent twin can be
//!   simulated ([`AbsFake::twin_on_create`]);
//! - `PATCH /api/users/{id}` merges booleans of `permissions` per field and
//!   applies `librariesAccessible` **only** when `permissions` is an object
//!   (otherwise 200 and nothing changes); an empty `password` is ignored;
//!   `isLocked` cannot be written; root cannot be changed by an admin (403);
//! - `DELETE /api/users/{id}`: nobody deletes themselves (400), root is
//!   refused (403), unknown 404;
//! - logins are case-insensitive and need `isActive`
//!   ([`AbsFake::login_works`]); a password change ends no session (only
//!   refresh tokens, which the fake does not model).
//!
//! Passwords are kept in the fake only to answer logins; they are never
//! part of a user object. Every request is kept (wiremock), so tests assert
//! the exact writes.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};

use secrecy::SecretString;
use serde_json::{Map, Value, json};
use url::Url;
use wiremock::matchers::any;
use wiremock::{Mock, MockServer, Request, Respond, ResponseTemplate};

use super::media_server::Write;
use crate::{AuthScheme, Endpoint, ServiceClient};
use starr_core::adapters::AdapterDescriptor;

/// The legacy token the fake puts into the user object of `id`: tests
/// assert it never leaves the adapter.
#[must_use]
pub fn legacy_token(id: &str) -> String {
    format!("eyJhbGciOiJIUzI1NiJ9.legacy-token-of-{id}")
}

#[allow(clippy::struct_excessive_bools)] // independent fake modes
#[derive(Debug, Default)]
struct State {
    /// User objects as `GET /api/users` shows them (without the token).
    users: Vec<Value>,
    libraries: Vec<Value>,
    /// Passwords per user ID.
    passwords: HashMap<String, String>,
    /// The user the API key acts as.
    key_user: String,
    next: i64,
    /// `POST /api/users` also creates an older account of the same name.
    twin_on_create: bool,
    /// `PATCH` answers 200 and changes nothing (a broken server or proxy).
    ignore_patches: bool,
    /// `PATCH` answers 500.
    fail_patches: bool,
    /// `POST /api/users` answers an object without the user's ID.
    create_without_id: bool,
    /// `POST /api/users` creates the user, then answers 502 (the answer is
    /// lost on the way back).
    lose_create_answer: bool,
}

fn text(status: u16, body: &str) -> ResponseTemplate {
    ResponseTemplate::new(status).set_body_string(body)
}

fn json_reply(body: &Value) -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_json(body)
}

/// Default permissions of a new user of `kind` (`User.js`
/// `getDefaultPermissionsForUserType`, 2.38.0).
fn default_permissions(kind: &str) -> Map<String, Value> {
    let elevated = kind == "root" || kind == "admin";
    let mut map = Map::new();
    for (key, value) in [
        ("download", true),
        ("update", elevated),
        ("delete", kind == "root"),
        ("upload", elevated),
        ("createEreader", elevated),
        ("accessAllLibraries", true),
        ("accessAllTags", true),
        ("accessExplicitContent", elevated),
        ("selectedTagsNotAccessible", false),
    ] {
        map.insert(key.to_owned(), Value::Bool(value));
    }
    map
}

/// The ID list in `value`, if it is a list of strings (ABS ignores others).
fn id_list(value: Option<&Value>) -> Option<Vec<Value>> {
    let list = value?.as_array()?;
    list.iter().all(Value::is_string).then(|| list.clone())
}

impl State {
    fn index(&self, id: &str) -> Option<usize> {
        self.users.iter().position(|u| u["id"] == id)
    }

    fn key_index(&self) -> Option<usize> {
        self.users
            .iter()
            .position(|u| u["username"] == self.key_user.as_str())
    }

    fn shown(&self, i: usize) -> Value {
        let mut user = self.users[i].clone();
        let id = user["id"].as_str().unwrap_or_default().to_owned();
        user["token"] = Value::String(legacy_token(&id));
        user
    }

    fn created_at(&mut self) -> i64 {
        self.next += 1;
        1_796_700_000_000 + self.next * 1000
    }

    fn create(&mut self, body: &Value) -> ResponseTemplate {
        let name = body["username"].as_str().unwrap_or_default().to_owned();
        let password = body["password"].as_str().unwrap_or_default().to_owned();
        if name.is_empty() || password.is_empty() {
            return text(400, "Username and password are required");
        }
        let kind = body["type"].as_str().unwrap_or("user").to_owned();
        if !["admin", "user", "guest"].contains(&kind.as_str()) {
            return text(400, "Invalid account type");
        }
        // Case-sensitive, as `checkUserExistsWithUsername`.
        if self.users.iter().any(|u| u["username"] == name.as_str()) {
            return text(400, "Username already taken");
        }
        let mut permissions = default_permissions(&kind);
        if let Some(asked) = body["permissions"].as_object() {
            for (key, value) in asked {
                if permissions.contains_key(key) && value.is_boolean() {
                    permissions.insert(key.clone(), value.clone());
                }
            }
        }
        let libraries = id_list(body.get("librariesAccessible"))
            .or_else(|| id_list(body["permissions"].get("librariesAccessible")))
            .unwrap_or_default();
        if self.twin_on_create {
            // Another create of the same name passed the check at the same
            // time and was stored first (ABS checks names in app code).
            self.twin_on_create = false;
            let created = self.created_at();
            let twin = format!("twin-{}", self.next);
            self.users.push(json!({
                "id": twin, "username": name, "email": null, "type": "user",
                "isActive": true, "isLocked": false, "lastSeen": null, "createdAt": created,
                "permissions": default_permissions("user"), "librariesAccessible": [],
                "itemTagsSelected": [], "hasOpenIDLink": false,
            }));
            self.passwords
                .insert(twin, "the twin's own password".to_owned());
        }
        let created = self.created_at();
        let id = format!("abs-{}", self.next);
        self.users.push(json!({
            "id": id, "username": name, "email": null, "type": kind,
            "isActive": body["isActive"].as_bool().unwrap_or(false), "isLocked": false,
            "lastSeen": null, "createdAt": created, "permissions": permissions,
            "librariesAccessible": libraries, "itemTagsSelected": [], "hasOpenIDLink": false,
        }));
        self.passwords.insert(id, password);
        let i = self.users.len() - 1;
        let mut user = self.shown(i);
        if self.lose_create_answer {
            return text(502, "Bad Gateway");
        }
        if self.create_without_id
            && let Some(map) = user.as_object_mut()
        {
            map.remove("id");
        }
        json_reply(&json!({ "user": user }))
    }

    fn update(&mut self, id: &str, body: &Value) -> ResponseTemplate {
        let Some(i) = self.index(id) else {
            return text(404, "Not Found");
        };
        let by_root = self
            .key_index()
            .is_some_and(|k| self.users[k]["type"] == "root");
        if self.users[i]["type"] == "root" && !by_root {
            return text(403, "Forbidden");
        }
        for key in ["id", "pash", "token", "extraData", "bookmarks"] {
            if body.get(key).is_some() {
                return text(400, &format!("Key \"{key}\" cannot be updated"));
            }
        }
        if self.fail_patches {
            return text(500, "Internal Server Error");
        }
        if !self.ignore_patches {
            if let Some(password) = body["password"].as_str().filter(|p| !p.is_empty()) {
                self.passwords.insert(id.to_owned(), password.to_owned());
            }
            let libraries = id_list(body.get("librariesAccessible"))
                .or_else(|| id_list(body["permissions"].get("librariesAccessible")));
            let user = &mut self.users[i];
            if let Some(asked) = body["permissions"].as_object() {
                let defaults = default_permissions(user["type"].as_str().unwrap_or("user"));
                if let Some(permissions) = user["permissions"].as_object_mut() {
                    for (key, value) in asked {
                        let known = permissions.contains_key(key) || defaults.contains_key(key);
                        if known && value.is_boolean() {
                            permissions.insert(key.clone(), value.clone());
                        }
                    }
                }
                // The trap: the list only lands next to a permissions object.
                if let Some(libraries) = libraries {
                    user["librariesAccessible"] = Value::Array(libraries);
                }
            }
            if let Some(active) = body.get("isActive").filter(|v| !v.is_null()) {
                user["isActive"] = Value::Bool(match active {
                    Value::Bool(b) => *b,
                    Value::Number(n) => n.as_f64().is_some_and(|n| n != 0.0),
                    Value::String(s) => !s.is_empty(),
                    _ => true,
                });
            }
        }
        json_reply(&json!({ "success": true, "user": self.shown(i) }))
    }

    fn delete(&mut self, id: &str) -> ResponseTemplate {
        if self.key_index().is_some_and(|k| self.users[k]["id"] == id) {
            return text(400, "Bad Request");
        }
        let Some(i) = self.index(id) else {
            return text(404, "Not Found");
        };
        if self.users[i]["type"] == "root" {
            return text(403, "Forbidden");
        }
        self.users.remove(i);
        self.passwords.remove(id);
        json_reply(&json!({ "success": true }))
    }
}

struct Responder {
    key: String,
    state: Arc<Mutex<State>>,
}

impl Respond for Responder {
    fn respond(&self, request: &Request) -> ResponseTemplate {
        assert!(
            !request.url.query().unwrap_or_default().contains("token"),
            "Starr never sends ?token="
        );
        if request.url.path() == "/status" {
            // Without credentials, as recorded.
            return json_reply(&json!({
                "app": "audiobookshelf", "serverVersion": "2.38.0", "isInit": true,
                "language": "en-us", "authMethods": ["local"],
            }));
        }
        let auth = request
            .headers
            .get("authorization")
            .and_then(|v| v.to_str().ok());
        if auth != Some(format!("Bearer {}", self.key).as_str()) {
            return text(401, "Unauthorized");
        }
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        let path = request.url.path().to_owned();
        let method = request.method.as_str();
        let body: Value = serde_json::from_slice(&request.body).unwrap_or(Value::Null);
        match (method, path.as_str()) {
            ("GET", "/api/me") => match state.key_index() {
                Some(i) => json_reply(&state.shown(i)),
                None => text(401, "Unauthorized"),
            },
            ("GET", "/api/libraries") => {
                json_reply(&json!({ "libraries": state.libraries.clone() }))
            }
            ("GET", "/api/users") => {
                let users: Vec<Value> = (0..state.users.len()).map(|i| state.shown(i)).collect();
                json_reply(&json!({ "users": users }))
            }
            ("POST", "/api/users") => state.create(&body),
            _ => match path.strip_prefix("/api/users/") {
                Some(id) => match method {
                    "GET" => match state.index(id) {
                        Some(i) => json_reply(&state.shown(i)),
                        None => text(404, "Not Found"),
                    },
                    "PATCH" => state.update(id, &body),
                    "DELETE" => state.delete(id),
                    _ => text(404, "Not Found"),
                },
                None => text(404, "Not Found"),
            },
        }
    }
}

/// The fake service.
pub struct AbsFake {
    pub server: MockServer,
    key: String,
    state: Arc<Mutex<State>>,
}

impl std::fmt::Debug for AbsFake {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AbsFake")
            .field("uri", &self.server.uri())
            .finish_non_exhaustive()
    }
}

impl AbsFake {
    /// Start a fake whose users are `users` (`{users: [...]}` as recorded)
    /// and libraries `libraries` (`{libraries: [...]}`); the API `key` acts
    /// as the user named `key_user`; `passwords` names the password of
    /// users that can log in (by exact username).
    ///
    /// # Panics
    /// If the fixtures do not parse (test code).
    pub async fn start(
        users: &str,
        libraries: &str,
        key: &str,
        key_user: &str,
        passwords: &[(&str, &str)],
    ) -> Self {
        let users: Value =
            serde_json::from_str(users).unwrap_or_else(|e| panic!("users fixture: {e}"));
        let libraries: Value =
            serde_json::from_str(libraries).unwrap_or_else(|e| panic!("libraries fixture: {e}"));
        let mut state = State {
            users: users["users"].as_array().cloned().unwrap_or_default(),
            libraries: libraries["libraries"]
                .as_array()
                .cloned()
                .unwrap_or_default(),
            key_user: key_user.to_owned(),
            ..State::default()
        };
        for user in &mut state.users {
            if let Some(map) = user.as_object_mut() {
                map.remove("token");
            }
        }
        for (name, password) in passwords {
            if let Some(id) = state
                .users
                .iter()
                .find(|u| u["username"] == *name)
                .and_then(|u| u["id"].as_str())
            {
                state
                    .passwords
                    .insert(id.to_owned(), (*password).to_owned());
            }
        }
        let state = Arc::new(Mutex::new(state));
        let server = MockServer::start().await;
        Mock::given(any())
            .respond_with(Responder {
                key: key.to_owned(),
                state: Arc::clone(&state),
            })
            .mount(&server)
            .await;
        Self {
            server,
            key: key.to_owned(),
            state,
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// A client for the fake with its API key.
    ///
    /// # Panics
    /// If the client cannot be built (test code).
    #[must_use]
    pub fn client(&self, descriptor: &AdapterDescriptor, auth: AuthScheme) -> ServiceClient {
        let base_url = Url::parse(&self.server.uri()).unwrap_or_else(|e| panic!("{e}"));
        ServiceClient::new(
            descriptor,
            Endpoint {
                base_url,
                auth,
                credential: SecretString::from(self.key.clone()),
            },
        )
        .unwrap_or_else(|e| panic!("{e}"))
    }

    /// The current user objects (without tokens).
    #[must_use]
    pub fn users(&self) -> Vec<Value> {
        self.lock().users.clone()
    }

    /// The users named exactly `name`.
    #[must_use]
    pub fn named(&self, name: &str) -> Vec<Value> {
        self.lock()
            .users
            .iter()
            .filter(|u| u["username"] == name)
            .cloned()
            .collect()
    }

    /// The user with this ID, if any.
    #[must_use]
    pub fn user(&self, id: &str) -> Option<Value> {
        let state = self.lock();
        state.index(id).map(|i| state.users[i].clone())
    }

    /// The ID of the one user named exactly `name`.
    ///
    /// # Panics
    /// If there is none (test code).
    #[must_use]
    pub fn id_of(&self, name: &str) -> String {
        self.lock()
            .users
            .iter()
            .find(|u| u["username"] == name)
            .and_then(|u| u["id"].as_str())
            .unwrap_or_else(|| panic!("no user {name:?}"))
            .to_owned()
    }

    /// Whether `name` (any case, as ABS logins) logs in with `password`
    /// now: an active account with that password.
    #[must_use]
    pub fn login_works(&self, name: &str, password: &str) -> bool {
        let state = self.lock();
        state.users.iter().any(|u| {
            u["username"]
                .as_str()
                .is_some_and(|n| n.eq_ignore_ascii_case(name))
                && u["isActive"] == Value::Bool(true)
                && u["id"]
                    .as_str()
                    .and_then(|id| state.passwords.get(id))
                    .is_some_and(|p| p == password)
        })
    }

    /// Change one user in place (by ID).
    ///
    /// # Panics
    /// If there is no such user (test code).
    pub fn edit_user(&self, id: &str, edit: impl FnOnce(&mut Map<String, Value>)) {
        let mut state = self.lock();
        let i = state.index(id).unwrap_or_else(|| panic!("no user {id:?}"));
        if let Some(user) = state.users[i].as_object_mut() {
            edit(user);
        }
    }

    /// The next create also makes an older twin of the same name.
    pub fn twin_on_create(&self) {
        self.lock().twin_on_create = true;
    }

    /// Answer every `PATCH` with 200 and change nothing.
    pub fn ignore_patches(&self) {
        self.lock().ignore_patches = true;
    }

    /// Answer every `PATCH` with 500.
    pub fn fail_patches(&self) {
        self.lock().fail_patches = true;
    }

    /// Answer creates without the new user's ID.
    pub fn create_without_id(&self) {
        self.lock().create_without_id = true;
    }

    /// Create users, then answer 502 instead of the new user.
    pub fn lose_create_answer(&self) {
        self.lock().lose_create_answer = true;
    }

    /// Every request other than `GET`, in order.
    pub async fn writes(&self) -> Vec<Write> {
        self.server
            .received_requests()
            .await
            .unwrap_or_default()
            .iter()
            .filter(|r| r.method.as_str() != "GET")
            .map(|r| Write {
                method: r.method.to_string(),
                target: r.url.path().to_owned(),
                body: serde_json::from_slice(&r.body).unwrap_or(Value::Null),
            })
            .collect()
    }
}
