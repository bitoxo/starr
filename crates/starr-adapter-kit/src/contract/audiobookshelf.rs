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
//! Podcasts (verified on 2.38.0 in a disposable container,
//! `PodcastController`/`PodcastManager` read in source):
//! - `GET /api/libraries/{id}/items?limit=&page=` pages the library's items
//!   from page 0 (`{results, total, limit, page}`); `GET /api/items/{id}`
//!   answers one item with its episodes (404 `Not Found`);
//! - `POST /api/podcasts` is admin only (403); it needs `media.metadata`
//!   (400), a known library (404 `Library not found`) and folder (404
//!   `Folder not found`) and a `path` inside that folder (400), and it
//!   dedupes **only by path**, across every library (400 `Podcast already
//!   exists`): the same feed or iTunes ID at another path is a second
//!   podcast. Numbers in `itunesId` are stored as text. A new podcast has
//!   no episode: subscribing downloads nothing;
//! - `POST /api/podcasts/feed {rssFeed}` (admin) answers the feed parsed
//!   ([`AbsFake::serve_feed`]), in feed order; an unknown feed 404;
//! - `POST /api/podcasts/{id}/download-episodes` (admin) queues the given
//!   episodes; it skips one whose enclosure URL is already queued or
//!   downloading for that item, but **not** one already downloaded (a
//!   second copy is stored); [`AbsFake::finish_downloads`] completes the
//!   queue;
//! - `GET /api/libraries/{id}/episode-downloads` answers
//!   `{currentDownload?, queue}` (the first queued entry is the current
//!   download; the key is absent while nothing downloads);
//! - `PATCH /api/items/{id}/media` sets `autoDownloadEpisodes` (403 without
//!   the update right); Audiobookshelf turning it off after failed feed
//!   checks is [`AbsFake::edit_item`];
//! - every podcast reply carries the feed URL (`media.metadata.feedUrl`),
//!   and error replies may echo it ([`AbsFake::echo_feed_in_errors`]): a
//!   test asserts it never reaches logs or errors. The fake panics on any
//!   write that sets `maxEpisodesToKeep` or deletes an item or episode.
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
    /// Library items (podcasts and books) with their episodes.
    items: Vec<Value>,
    /// Parsed feeds by URL: what `POST /api/podcasts/feed` answers.
    feeds: HashMap<String, Value>,
    /// Episode downloads in order; the first is the current one.
    downloads: Vec<Value>,
    /// The downloads complete right after the next read of the item list or
    /// of the queue.
    finish_after_read: bool,
    /// Error replies of podcast writes quote the feed URL (as a broken
    /// proxy or a future version might).
    echo_feed_in_errors: bool,
    /// `POST /api/podcasts` creates the podcast, then answers 502.
    lose_podcast_answer: bool,
    /// Item pages report one item more than there is (a listing that never
    /// completes).
    overcount_items: bool,
    /// `POST /api/podcasts/feed` answers more than 16 MiB (a feed with a
    /// very long back catalogue).
    oversized_feeds: bool,
    /// What `/status` reports instead of 2.38.0.
    server_version: Option<String>,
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

/// A feed URL echoed into an error reply, when the fake is asked to.
fn echoing(state: &State, status: u16, body: &str, feed: &str) -> ResponseTemplate {
    if state.echo_feed_in_errors {
        text(status, &format!("{body} ({feed})"))
    } else {
        text(status, body)
    }
}

fn is_admin(user: &Value) -> bool {
    matches!(user["type"].as_str(), Some("admin" | "root"))
}

/// The text form Audiobookshelf stores for `itunesId` (numbers become text).
fn itunes_text(value: &Value) -> Value {
    match value {
        Value::Number(n) => Value::String(n.to_string()),
        Value::String(_) => value.clone(),
        _ => Value::Null,
    }
}

impl State {
    fn key_user_value(&self) -> Option<&Value> {
        self.key_index().map(|i| &self.users[i])
    }

    fn key_is_admin(&self) -> bool {
        self.key_user_value().is_some_and(is_admin)
    }

    fn item_index(&self, id: &str) -> Option<usize> {
        self.items.iter().position(|i| i["id"] == id)
    }

    fn library(&self, id: &str) -> Option<&Value> {
        self.libraries.iter().find(|l| l["id"] == id)
    }

    fn items_page(&self, library: &str, query: &HashMap<String, String>) -> ResponseTemplate {
        if self.library(library).is_none() {
            return text(404, "Library not found");
        }
        let all: Vec<&Value> = self
            .items
            .iter()
            .filter(|i| i["libraryId"] == library)
            .collect();
        let limit: usize = query.get("limit").and_then(|l| l.parse().ok()).unwrap_or(0);
        let page: usize = query.get("page").and_then(|p| p.parse().ok()).unwrap_or(0);
        let results: Vec<Value> = if limit == 0 {
            all.iter().map(|i| (*i).clone()).collect()
        } else {
            all.iter()
                .skip(page * limit)
                .take(limit)
                .map(|i| (*i).clone())
                .collect()
        };
        json_reply(&json!({
            "results": results,
            "total": all.len() + usize::from(self.overcount_items),
            "limit": limit, "page": page,
            "mediaType": "podcast", "minified": false,
        }))
    }

    fn create_podcast(&mut self, body: &Value) -> ResponseTemplate {
        if !self.key_is_admin() {
            return text(403, "Forbidden");
        }
        let feed = body["media"]["metadata"]["feedUrl"]
            .as_str()
            .unwrap_or_default()
            .to_owned();
        if !body["media"]["metadata"].is_object() {
            return text(
                400,
                "Invalid request body. \"media\" and \"media.metadata\" are required",
            );
        }
        let library_id = body["libraryId"].as_str().unwrap_or_default().to_owned();
        let Some(library) = self.library(&library_id).cloned() else {
            return text(404, "Library not found");
        };
        let folder_id = body["folderId"].as_str().unwrap_or_default();
        let Some(folder) = library["folders"]
            .as_array()
            .and_then(|f| f.iter().find(|f| f["id"] == folder_id))
            .cloned()
        else {
            return text(404, "Folder not found");
        };
        let path = body["path"].as_str().unwrap_or_default().trim().to_owned();
        if path.is_empty() {
            return text(
                400,
                "Invalid request body. \"path\" must be a non-empty string",
            );
        }
        let base = folder["fullPath"].as_str().unwrap_or_default();
        if !path.starts_with(&format!("{}/", base.trim_end_matches('/'))) {
            return text(
                400,
                "Podcast path must be inside the selected library folder",
            );
        }
        // Deduped by path only, across every library.
        if self.items.iter().any(|i| i["path"] == path.as_str()) {
            return echoing(self, 400, "Podcast already exists", &feed);
        }
        let metadata = &body["media"]["metadata"];
        self.next += 1;
        let id = format!("pod-{}", self.next);
        let item = json!({
            "id": id, "libraryId": library_id, "folderId": folder_id, "path": path,
            "relPath": path.rsplit('/').next().unwrap_or_default(),
            "addedAt": 1_796_756_000_000_i64 + self.next * 1000, "mediaType": "podcast",
            "isFile": false, "isMissing": false, "isInvalid": false,
            "media": {
                "id": format!("media-{}", self.next), "libraryItemId": id,
                "autoDownloadEpisodes": body["media"]["autoDownloadEpisodes"].as_bool().unwrap_or(false),
                "autoDownloadSchedule": "0 * * * *", "maxEpisodesToKeep": 0,
                "maxNewEpisodesToDownload": 3, "lastEpisodeCheck": null, "coverPath": null, "tags": [],
                "metadata": {
                    "title": metadata["title"], "author": metadata["author"],
                    "feedUrl": metadata["feedUrl"], "imageUrl": metadata["imageUrl"],
                    "itunesId": itunes_text(&metadata["itunesId"]),
                    "itunesPageUrl": null, "itunesArtistId": null, "description": null,
                    "explicit": false, "genres": [], "language": null, "releaseDate": null,
                    "type": null,
                },
                "episodes": [], "numEpisodes": 0, "size": 0,
            },
        });
        self.items.push(item.clone());
        if self.lose_podcast_answer {
            return text(502, "Bad Gateway");
        }
        json_reply(&item)
    }

    fn feed(&self, body: &Value) -> ResponseTemplate {
        if !self.key_is_admin() {
            return text(403, "Forbidden");
        }
        let url = body["rssFeed"].as_str().unwrap_or_default();
        if self.oversized_feeds {
            let padding = " ".repeat(16 * 1024 * 1024 + 1);
            return ResponseTemplate::new(200)
                .set_body_raw(format!("{padding}{{}}"), "application/json");
        }
        match self.feeds.get(url) {
            Some(podcast) => json_reply(&json!({ "podcast": podcast })),
            None => echoing(
                self,
                404,
                "Podcast RSS feed request failed or invalid response data",
                url,
            ),
        }
    }

    fn download_episodes(&mut self, id: &str, body: &Value) -> ResponseTemplate {
        if !self.key_is_admin() {
            return text(403, "Forbidden");
        }
        let Some(i) = self.item_index(id) else {
            return text(404, "Not Found");
        };
        let Some(episodes) = body.as_array().filter(|e| !e.is_empty()) else {
            return text(400, "Bad Request");
        };
        let library = self.items[i]["libraryId"].clone();
        for episode in episodes {
            let url = episode["enclosure"]["url"].clone();
            // Skipped only while queued or downloading for this item.
            if self
                .downloads
                .iter()
                .any(|d| d["url"] == url && d["libraryItemId"] == id)
            {
                continue;
            }
            self.next += 1;
            self.downloads.push(json!({
                "id": format!("dl-{}", self.next), "libraryItemId": id, "libraryId": library,
                "url": url, "guid": episode["guid"], "episodeDisplayTitle": episode["title"],
                "publishedAt": episode["publishedAt"], "isFinished": false, "failed": false,
                "podcastTitle": self.items[i]["media"]["metadata"]["title"],
                "episode": episode.clone(),
            }));
        }
        text(200, "OK")
    }

    fn episode_downloads(&self, library: &str) -> ResponseTemplate {
        if self.library(library).is_none() {
            return text(404, "Not Found");
        }
        let shown = |d: &Value| {
            let mut d = d.clone();
            if let Some(map) = d.as_object_mut() {
                map.remove("episode");
            }
            d
        };
        let mut reply = Map::new();
        if let Some(current) = self.downloads.first().filter(|d| d["libraryId"] == library) {
            reply.insert("currentDownload".to_owned(), shown(current));
        }
        let queue: Vec<Value> = self
            .downloads
            .iter()
            .skip(1)
            .filter(|d| d["libraryId"] == library)
            .map(shown)
            .collect();
        reply.insert("queue".to_owned(), Value::Array(queue));
        json_reply(&Value::Object(reply))
    }

    fn update_media(&mut self, id: &str, body: &Value) -> ResponseTemplate {
        let may_update = self
            .key_user_value()
            .is_some_and(|u| is_admin(u) || u["permissions"]["update"] == true);
        if !may_update {
            return text(403, "Forbidden");
        }
        let Some(i) = self.item_index(id) else {
            return text(404, "Not Found");
        };
        if let Some(on) = body.get("autoDownloadEpisodes").and_then(Value::as_bool) {
            self.items[i]["media"]["autoDownloadEpisodes"] = Value::Bool(on);
        }
        json_reply(&json!({ "updated": true, "libraryItem": self.items[i].clone() }))
    }

    fn finish_downloads(&mut self) {
        for download in std::mem::take(&mut self.downloads) {
            let id = download["libraryItemId"].as_str().unwrap_or_default();
            let Some(i) = self.item_index(id) else {
                continue;
            };
            self.next += 1;
            let episode = &download["episode"];
            let stored = json!({
                "id": format!("ep-{}", self.next), "libraryItemId": id,
                "guid": episode["guid"], "title": episode["title"],
                "publishedAt": episode["publishedAt"], "pubDate": episode["pubDate"],
                "enclosure": episode["enclosure"],
                "audioFile": { "metadata": { "filename": format!("episode-{}.mp3", self.next) } },
            });
            let media = &mut self.items[i]["media"];
            if let Some(episodes) = media["episodes"].as_array_mut() {
                episodes.push(stored);
                let count = episodes.len();
                media["numEpisodes"] = json!(count);
            }
        }
    }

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
        assert!(
            request.method.as_str() == "GET"
                || !String::from_utf8_lossy(&request.body).contains("maxEpisodesToKeep"),
            "Starr never sets maxEpisodesToKeep"
        );
        assert!(
            !(request.method.as_str() == "DELETE"
                && (request.url.path().starts_with("/api/items/")
                    || request.url.path().starts_with("/api/podcasts/"))),
            "Starr never deletes podcasts or episodes"
        );
        if request.url.path() == "/status" {
            let version = self
                .state
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .server_version
                .clone()
                .unwrap_or_else(|| "2.38.0".to_owned());
            // Without credentials, as recorded.
            return json_reply(&json!({
                "app": "audiobookshelf", "serverVersion": version, "isInit": true,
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
        let query: HashMap<String, String> = request.url.query_pairs().into_owned().collect();
        if let Some(reply) = podcast_route(&mut state, method, &path, &query, &body) {
            let listing = path.starts_with("/api/libraries/");
            if listing && std::mem::take(&mut state.finish_after_read) {
                state.finish_downloads();
            }
            return reply;
        }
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

/// The podcast routes; `None` for every other request.
fn podcast_route(
    state: &mut State,
    method: &str,
    path: &str,
    query: &HashMap<String, String>,
    body: &Value,
) -> Option<ResponseTemplate> {
    let parts: Vec<&str> = path.trim_start_matches('/').split('/').collect();
    Some(match (method, parts.as_slice()) {
        ("GET", ["api", "libraries", id, "items"]) => state.items_page(id, query),
        ("GET", ["api", "libraries", id, "episode-downloads"]) => state.episode_downloads(id),
        ("GET", ["api", "items", id]) => match state.item_index(id) {
            Some(i) => json_reply(&state.items[i]),
            None => text(404, "Not Found"),
        },
        ("PATCH", ["api", "items", id, "media"]) => state.update_media(id, body),
        ("POST", ["api", "podcasts"]) => state.create_podcast(body),
        ("POST", ["api", "podcasts", "feed"]) => state.feed(body),
        ("POST", ["api", "podcasts", id, "download-episodes"]) => state.download_episodes(id, body),
        _ => return None,
    })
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

    /// Add library items as a recorded items page lists them
    /// (`{results: [...]}`); podcasts without an `episodes` list get an
    /// empty one.
    ///
    /// # Panics
    /// If the fixture does not parse (test code).
    pub fn seed_items(&self, page: &str) {
        let page: Value =
            serde_json::from_str(page).unwrap_or_else(|e| panic!("items fixture: {e}"));
        let mut state = self.lock();
        for mut item in page["results"].as_array().cloned().unwrap_or_default() {
            if item["media"]["episodes"].is_null() {
                item["media"]["episodes"] = json!([]);
            }
            state.items.push(item);
        }
    }

    /// Answer `POST /api/podcasts/feed` for `url` with this parsed feed
    /// (`{metadata, episodes}` as Audiobookshelf answers it).
    pub fn serve_feed(&self, url: &str, podcast: Value) {
        self.lock().feeds.insert(url.to_owned(), podcast);
    }

    /// The library items (with episodes), in order.
    #[must_use]
    pub fn items(&self) -> Vec<Value> {
        self.lock().items.clone()
    }

    /// The item with this ID.
    ///
    /// # Panics
    /// If there is none (test code).
    #[must_use]
    pub fn item(&self, id: &str) -> Value {
        let state = self.lock();
        let i = state
            .item_index(id)
            .unwrap_or_else(|| panic!("no item {id:?}"));
        state.items[i].clone()
    }

    /// Change one library item in place (Audiobookshelf turning
    /// auto-download off after failed feed checks, an operator's change).
    ///
    /// # Panics
    /// If there is no such item (test code).
    pub fn edit_item(&self, id: &str, edit: impl FnOnce(&mut Value)) {
        let mut state = self.lock();
        let i = state
            .item_index(id)
            .unwrap_or_else(|| panic!("no item {id:?}"));
        edit(&mut state.items[i]);
    }

    /// The episode downloads queued or running, in order.
    #[must_use]
    pub fn downloads(&self) -> Vec<Value> {
        self.lock().downloads.clone()
    }

    /// Complete every queued download: each becomes an episode of its
    /// podcast (a second copy if one is there already).
    pub fn finish_downloads(&self) {
        self.lock().finish_downloads();
    }

    /// Complete every queued download right after the next read of the item
    /// list or of the queue: between the two reads of one look at a podcast.
    pub fn finish_downloads_after_next_read(&self) {
        self.lock().finish_after_read = true;
    }

    /// Quote the feed URL in error replies of podcast writes.
    pub fn echo_feed_in_errors(&self) {
        self.lock().echo_feed_in_errors = true;
    }

    /// Create podcasts, then answer 502 instead of the new item.
    pub fn lose_podcast_answer(&self) {
        self.lock().lose_podcast_answer = true;
    }

    /// Report this server version on `/status`.
    pub fn serve_version(&self, version: &str) {
        self.lock().server_version = Some(version.to_owned());
    }

    /// Answer every feed parse with more than 16 MiB.
    pub fn oversize_feeds(&self) {
        self.lock().oversized_feeds = true;
    }

    /// Report one item more than there is on every items page.
    pub fn overcount_items(&self) {
        self.lock().overcount_items = true;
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
