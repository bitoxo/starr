//! A fake Navidrome that keeps playlists. It answers as throwaway 0.58.5,
//! 0.61.0, 0.64.2 and 0.65.0 servers did where Starr depends on it
//! (`docs/concept/capabilities.md`):
//! - `GET /api/playlist` lists all playlists for an administrator;
//! - `POST /api/playlist` makes an empty one that belongs to the login;
//! - `PUT /api/playlist/{id}` takes a field that is not sent as empty, as
//!   0.61 does, and a new `ownerId` from an administrator;
//! - `POST /api/playlist/{id}/tracks` appends; unknown IDs are answered as
//!   added. Before 0.65 they stay in the list unseen and hold a position;
//! - `DELETE /api/playlist/{id}/tracks?id=` removes positions, and the
//!   others move up;
//! - `POST /api/playlist/{id}/image` exists since 0.61.0;
//! - `GET /api/user` lists every account and `GET /api/library` the one
//!   library, enough for a scan of the accounts;
//! - everything under `/api/` needs the token of the last login.
//!
//! [`PlaylistsState::give_new_ids`] does what the update to 0.64.0 did.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use secrecy::SecretString;
use serde_json::{Value, json};
use starr_core::adapters::AdapterDescriptor;
use url::Url;
use wiremock::matchers::any;
use wiremock::{Mock, MockServer, Request, Respond, ResponseTemplate};

use crate::{AuthScheme, Endpoint, LoginCredential, ServiceClient};

/// The administrator Starr logs in as, and its account's ID.
pub const ADMIN: &str = "boss";
pub const ADMIN_ID: &str = "id-boss";

#[derive(Debug, Clone, Default, PartialEq)]
pub struct FakePlaylist {
    pub id: String,
    /// `id-<name>`.
    pub owner_id: String,
    pub name: String,
    pub comment: String,
    pub public: bool,
    pub tracks: Vec<String>,
    /// The bytes of the uploaded form.
    pub cover: Vec<u8>,
    pub rules: Value,
}

/// A request that fails once.
#[derive(Debug, Clone)]
pub struct Fault {
    pub method: &'static str,
    /// What the path ends with.
    pub path: &'static str,
    /// It takes effect, only the answer is lost.
    pub applied: bool,
    pub status: u16,
}

/// What the fake knows and how it behaves; change it at any time.
#[derive(Debug, Default)]
pub struct PlaylistsState {
    pub version: String,
    /// IDs of the accounts.
    pub accounts: Vec<String>,
    /// Names of accounts by ID, where it is not the ID.
    pub names: Vec<(String, String)>,
    /// IDs of the tracks.
    pub songs: Vec<String>,
    /// Those of them whose file is gone.
    pub missing: Vec<String>,
    /// Those of them in library 2, which only the administrator sees.
    pub elsewhere: Vec<String>,
    pub playlists: Vec<FakePlaylist>,
    pub faults: Vec<Fault>,
    /// Forgets the session before this write, counted down from 1.
    pub expires_at_write: Option<usize>,
    /// These are answered as songs but not taken into a playlist.
    pub refused: Vec<String>,
    /// The list of playlists says it is longer than it is.
    pub list_incomplete: bool,
    /// So does the list of accounts.
    pub accounts_incomplete: bool,
    /// The member changes the tracks to these right before the request for
    /// a playlist's tracks with this number, counted down from 1.
    pub member_edits: Option<(usize, Vec<String>)>,
    /// Successful logins; the token carries their number.
    pub logins: usize,
    session: usize,
    made: usize,
    /// Every request but `GET`s and logins, `METHOD path?query`.
    pub writes: Vec<String>,
}

fn found(body: &Value) -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_json(body)
}

fn text(body: &Value, name: &str) -> String {
    body[name].as_str().unwrap_or_default().to_owned()
}

impl PlaylistsState {
    fn minor(&self) -> u32 {
        let minor = self.version.split('.').nth(1);
        minor.and_then(|m| m.parse().ok()).unwrap_or_default()
    }

    fn name_of(&self, id: &str) -> String {
        let named = self.names.iter().find(|(of, _)| of == id);
        named.map_or_else(|| id.to_owned(), |(_, name)| name.clone())
    }

    fn user(&self, id: &str) -> Value {
        json!({ "id": id, "userName": self.name_of(id), "name": self.name_of(id),
            "libraries": [{ "id": 1, "name": "Music" }], "isAdmin": id == ADMIN_ID,
            "createdAt": "2026-11-01T00:00:00Z" })
    }

    /// What the update to 0.64.0 did: every account gets a new ID,
    /// `<id>-new`, under the same name, and the playlists follow their
    /// owners. With `playlists`, these get new IDs as well; 0.64.0 left
    /// some of them as they were.
    pub fn give_new_ids(&mut self, playlists: bool) {
        let renamed: Vec<(String, String)> = self
            .accounts
            .iter()
            .map(|id| (format!("{id}-new"), self.name_of(id)))
            .collect();
        self.accounts = renamed.iter().map(|(id, _)| id.clone()).collect();
        self.names = renamed;
        for playlist in &mut self.playlists {
            playlist.owner_id = format!("{}-new", playlist.owner_id);
            if playlists {
                playlist.id = format!("{}-new", playlist.id);
            }
        }
    }

    /// The playlist with this ID.
    ///
    /// # Panics
    /// If there is none (test code).
    pub fn playlist(&mut self, id: &str) -> &mut FakePlaylist {
        self.playlists
            .iter_mut()
            .find(|p| p.id == id)
            .unwrap_or_else(|| panic!("no playlist {id}"))
    }

    fn respond(&mut self, request: &Request) -> ResponseTemplate {
        let method = request.method.as_str();
        let path = request.url.path();
        if path == "/rest/ping" {
            return found(&json!({ "subsonic-response": {
                "type": "navidrome", "serverVersion": self.version } }));
        }
        if path == "/auth/login" {
            self.logins += 1;
            self.session = self.logins;
            return found(&json!({ "id": ADMIN_ID, "isAdmin": true, "name": ADMIN,
                "token": format!("session-{}", self.logins), "username": ADMIN }));
        }
        if method != "GET" {
            let query = request.url.query().map(|q| format!("?{q}"));
            self.writes
                .push(format!("{method} {path}{}", query.unwrap_or_default()));
            match &mut self.expires_at_write {
                Some(1) => {
                    self.expires_at_write = None;
                    self.session = 0;
                }
                Some(left) => *left -= 1,
                None => {}
            }
        }
        let token = request.headers.get("x-nd-authorization");
        if token.and_then(|t| t.to_str().ok()) != Some(&*format!("Bearer session-{}", self.session))
        {
            return ResponseTemplate::new(401)
                .set_body_json(json!({ "error": "Not authenticated" }));
        }
        let fault = self
            .faults
            .iter()
            .position(|f| f.method == method && path.ends_with(f.path));
        match fault.map(|at| self.faults.remove(at)) {
            Some(fault) => {
                if fault.applied {
                    self.api(request, method, path);
                }
                ResponseTemplate::new(fault.status)
            }
            None => self.api(request, method, path),
        }
    }

    fn api(&mut self, request: &Request, method: &str, path: &str) -> ResponseTemplate {
        let asked: Vec<String> = request
            .url
            .query_pairs()
            .filter(|(k, _)| k == "id")
            .map(|(_, v)| v.into_owned())
            .collect();
        let body: Value = serde_json::from_slice(&request.body).unwrap_or_default();
        let parts: Vec<&str> = path.split('/').skip(2).collect();
        match (method, &*parts) {
            ("GET", ["user", id]) if self.accounts.iter().any(|a| a == id) => found(&self.user(id)),
            ("GET", ["user"]) => {
                let all: Vec<Value> = self.accounts.iter().map(|id| self.user(id)).collect();
                let total = all.len() + usize::from(self.accounts_incomplete);
                found(&json!(all)).insert_header("x-total-count", total.to_string().as_str())
            }
            ("GET", ["library"]) => {
                found(&json!([{ "id": 1, "name": "Music" }])).insert_header("x-total-count", "1")
            }
            ("GET", ["song"]) => {
                // Without IDs, the whole list on one page.
                let songs: Vec<Value> = self
                    .songs
                    .iter()
                    .filter(|s| asked.is_empty() || asked.contains(s))
                    .map(|s| {
                        json!({ "id": s, "title": s, "artist": "Artist", "path": format!("{s}.flac"),
                            "missing": self.missing.contains(s),
                            "libraryId": if self.elsewhere.contains(s) { 2 } else { 1 } })
                    })
                    .collect();
                found(&json!(songs))
                    .insert_header("x-total-count", songs.len().to_string().as_str())
            }
            ("GET", ["playlist"]) => {
                let all: Vec<Value> = self
                    .playlists
                    .iter()
                    .map(|p| {
                        json!({ "id": p.id, "name": p.name, "comment": p.comment,
                            "ownerId": p.owner_id, "ownerName": self.name_of(&p.owner_id).replace("id-", ""),
                            "public": p.public, "rules": p.rules,
                            "uploadedImage": if p.cover.is_empty() { "" } else { "cover.png" } })
                    })
                    .collect();
                let total = all.len() + usize::from(self.list_incomplete);
                found(&json!(all)).insert_header("x-total-count", total.to_string().as_str())
            }
            ("POST", ["playlist"]) => {
                self.made += 1;
                let id = format!("made-{}", self.made);
                self.playlists.push(FakePlaylist {
                    id: id.clone(),
                    owner_id: ADMIN_ID.to_owned(),
                    name: text(&body, "name"),
                    comment: text(&body, "comment"),
                    public: body["public"] == true,
                    ..FakePlaylist::default()
                });
                found(&json!({ "id": id }))
            }
            (_, ["playlist", id, rest @ ..]) => {
                match self.playlists.iter().position(|p| p.id == *id) {
                    Some(at) => self.one(at, method, rest, &asked, &body, &request.body),
                    // 0.61 and older answer 500 for one that is gone.
                    None if self.minor() <= 61 => ResponseTemplate::new(500)
                        .set_body_json(json!({ "error": "data not found" })),
                    None => ResponseTemplate::new(404),
                }
            }
            _ => ResponseTemplate::new(404),
        }
    }

    fn one(
        &mut self,
        at: usize,
        method: &str,
        rest: &[&str],
        asked: &[String],
        body: &Value,
        raw: &[u8],
    ) -> ResponseTemplate {
        let minor = self.minor();
        let playlist = &mut self.playlists[at];
        match (method, rest) {
            ("GET", ["tracks"]) => {
                match &mut self.member_edits {
                    Some((1, tracks)) => {
                        playlist.tracks = std::mem::take(tracks);
                        self.member_edits = None;
                    }
                    Some((left, _)) => *left -= 1,
                    None => {}
                }
                let tracks: Vec<Value> = playlist
                    .tracks
                    .iter()
                    .enumerate()
                    .filter(|(_, t)| self.songs.contains(t))
                    .map(|(i, t)| json!({ "id": (i + 1).to_string(), "mediaFileId": t, "title": "Secret" }))
                    .collect();
                return found(&json!(tracks));
            }
            ("POST", ["tracks"]) => {
                let ids = body["ids"].as_array().cloned().unwrap_or_default();
                let ids = ids.iter().filter_map(Value::as_str).map(str::to_owned);
                playlist.tracks.extend(ids.filter(|id| {
                    !self.refused.contains(id) && (minor < 65 || self.songs.contains(id))
                }));
            }
            ("DELETE", ["tracks"]) => {
                let mut position = 0;
                playlist.tracks.retain(|_| {
                    position += 1;
                    !asked.contains(&position.to_string())
                });
            }
            ("PUT", []) => {
                let owner = text(body, "ownerId");
                if !owner.is_empty() {
                    playlist.owner_id = owner;
                }
                playlist.name = text(body, "name");
                playlist.comment = text(body, "comment");
                playlist.public = body["public"] == true;
                playlist.rules = body["rules"].clone();
            }
            ("DELETE", []) => {
                self.playlists.remove(at);
            }
            ("POST", ["image"]) if minor >= 61 => raw.clone_into(&mut playlist.cover),
            _ => return ResponseTemplate::new(404),
        }
        found(&json!({}))
    }
}

struct Responder(Arc<Mutex<PlaylistsState>>);

impl Respond for Responder {
    fn respond(&self, request: &Request) -> ResponseTemplate {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .respond(request)
    }
}

/// The fake service.
#[derive(Debug)]
pub struct NavidromePlaylistsFake {
    pub server: MockServer,
    state: Arc<Mutex<PlaylistsState>>,
}

impl NavidromePlaylistsFake {
    /// Start it as `version`, with the accounts `id-boss` (Starr's), `id-mia`
    /// and `id-noah` and the songs `a` to `f`.
    pub async fn start(version: &str) -> Self {
        let state = Arc::new(Mutex::new(PlaylistsState {
            version: version.to_owned(),
            accounts: [ADMIN_ID, "id-mia", "id-noah"].map(str::to_owned).into(),
            songs: ["a", "b", "c", "d", "e", "f"].map(str::to_owned).into(),
            ..PlaylistsState::default()
        }));
        let server = MockServer::start().await;
        Mock::given(any())
            .respond_with(Responder(Arc::clone(&state)))
            .mount(&server)
            .await;
        Self { server, state }
    }

    /// What it knows and how it behaves.
    pub fn state(&self) -> MutexGuard<'_, PlaylistsState> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// A client with Starr's login.
    ///
    /// # Panics
    /// If it cannot be built (test code).
    #[must_use]
    pub fn client(&self, descriptor: &AdapterDescriptor, auth: AuthScheme) -> ServiceClient {
        let password = SecretString::from("throwaway-1".to_owned());
        let endpoint = Endpoint {
            base_url: Url::parse(&self.server.uri()).unwrap_or_else(|e| panic!("{e}")),
            auth,
            credential: LoginCredential::encode(ADMIN, &password),
        };
        ServiceClient::new(descriptor, endpoint).unwrap_or_else(|e| panic!("{e}"))
    }
}
