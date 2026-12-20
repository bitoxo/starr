//! A fake Navidrome for reading play histories and the track list, seeded from the Navidrome
//! adapter's fixtures **recorded** from a throwaway 0.65.0. It answers as
//! that server did (both were compared, see the fixtures' README):
//! - `POST /auth/login` checks name and password; 401 for a wrong one, 429
//!   while logins are locked;
//! - `GET /api/scrobble` lists the plays of the logged-in account only, by
//!   ID, from `_start` to `_end`, with the total in `X-Total-Count`; 404
//!   before 0.64.0;
//! - `GET /api/song` and `GET /api/artist` answer with those of the IDs in
//!   `id` they know and leave out the others;
//! - `GET /api/song` without `id` lists all songs by ID, from `_start` to
//!   `_end`, those with a missing file included, with the total in
//!   `X-Total-Count`;
//! - everything under `/api/` needs the token of a login.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use serde_json::{Value, json};
use wiremock::matchers::any;
use wiremock::{Mock, MockServer, Request, Respond, ResponseTemplate};

/// An account with its password and the plays recorded for it.
#[derive(Debug, Clone)]
pub struct PlaysAccount {
    pub name: String,
    pub password: String,
    /// As `/api/scrobble` lists them, oldest recorded first.
    pub plays: Vec<Value>,
}

impl PlaysAccount {
    /// The server recorded another play.
    pub fn play(&mut self, song_id: &str, played_at: i64) {
        let last = self.plays.last().and_then(|p| p["id"].as_u64());
        self.plays.push(json!({
            "id": last.unwrap_or_default() + 1,
            "mediaFileId": song_id,
            "submissionTime": played_at,
        }));
    }
}

/// What the fake knows and how it behaves; change it at any time.
#[derive(Debug, Clone, Default)]
pub struct PlaysState {
    pub version: String,
    pub accounts: Vec<PlaysAccount>,
    /// As `/api/song` and `/api/artist` list them.
    pub songs: Vec<Value>,
    pub artists: Vec<Value>,
    /// Every login is refused with 429.
    pub logins_locked: bool,
    /// Everything answers 502, as a proxy does for a stopped server.
    pub down: bool,
    /// Goes [`Self::down`] after this many more answers to `/api/scrobble`.
    pub down_after: Option<usize>,
    /// These requests to `/api/scrobble`, counted from 1, are refused with
    /// 429.
    pub busy_at: Vec<usize>,
    /// Requests to `/api/scrobble` so far.
    pub scrobble_requests: usize,
    /// Purges this song with its plays after this many more answers to
    /// `/api/scrobble`.
    pub purge_after: Option<(usize, String)>,
    /// Logins tried, whatever came of them.
    pub logins: usize,
    /// Names of the accounts that are administrators.
    pub admins: Vec<String>,
    /// Pages of the track list asked for so far.
    pub track_pages: usize,
    /// This page of the track list, counted from 1, answers 502.
    pub track_page_fails: Option<usize>,
    /// Songs the scanner finds after the first page of the track list.
    pub found_while_listing: Vec<Value>,
    /// The track list has no `X-Total-Count`.
    pub no_track_total: bool,
}

impl PlaysState {
    /// The account called `name`.
    ///
    /// # Panics
    /// If there is none (test code).
    pub fn account(&mut self, name: &str) -> &mut PlaysAccount {
        self.accounts
            .iter_mut()
            .find(|a| a.name == name)
            .unwrap_or_else(|| panic!("no account {name}"))
    }

    fn login(&mut self, body: &Value) -> ResponseTemplate {
        self.logins += 1;
        if self.logins_locked {
            return ResponseTemplate::new(429)
                .insert_header("retry-after", "20")
                .set_body_string("Too Many Requests\n");
        }
        let account = self
            .accounts
            .iter()
            .find(|a| body["username"] == *a.name && body["password"] == *a.password);
        match account {
            Some(account) => ResponseTemplate::new(200).set_body_json(json!({
                "id": account.name, "isAdmin": self.admins.contains(&account.name),
                "name": account.name,
                "token": format!("session-of-{}", account.name), "username": account.name,
            })),
            None => ResponseTemplate::new(401)
                .set_body_json(json!({ "error": "Invalid username or password" })),
        }
    }

    fn scrobbles(&mut self, account: usize, start: usize, end: usize) -> ResponseTemplate {
        self.scrobble_requests += 1;
        if self.busy_at.contains(&self.scrobble_requests) {
            return ResponseTemplate::new(429).insert_header("retry-after", "1");
        }
        let plays = &self.accounts[account].plays;
        let end = end.min(plays.len());
        let page = plays.get(start..end).unwrap_or_default().to_vec();
        let reply = ResponseTemplate::new(200)
            .insert_header("x-total-count", plays.len().to_string().as_str())
            .set_body_json(page);
        match &mut self.down_after {
            Some(0) => self.down = true,
            Some(left) => *left -= 1,
            None => {}
        }
        match &mut self.purge_after {
            Some((0, _)) => {
                if let Some((_, song)) = self.purge_after.take() {
                    self.songs.retain(|s| s["id"] != *song);
                    for account in &mut self.accounts {
                        account.plays.retain(|p| p["mediaFileId"] != *song);
                    }
                }
            }
            Some((left, _)) => *left -= 1,
            None => {}
        }
        reply
    }

    fn track_list(&mut self, start: usize, end: usize) -> ResponseTemplate {
        self.track_pages += 1;
        if self.track_page_fails == Some(self.track_pages) {
            return ResponseTemplate::new(502);
        }
        self.songs
            .sort_by(|a, b| a["id"].as_str().cmp(&b["id"].as_str()));
        let end = end.min(self.songs.len());
        let page = self.songs.get(start..end).unwrap_or_default().to_vec();
        let mut reply = ResponseTemplate::new(200).set_body_json(page);
        if !self.no_track_total {
            reply = reply.insert_header("x-total-count", self.songs.len().to_string().as_str());
        }
        let found = std::mem::take(&mut self.found_while_listing);
        self.songs.extend(found);
        reply
    }

    fn respond(&mut self, request: &Request) -> ResponseTemplate {
        if self.down {
            return ResponseTemplate::new(502);
        }
        match (request.method.as_str(), request.url.path()) {
            ("GET", "/rest/ping") => {
                return ResponseTemplate::new(200).set_body_json(json!({
                    "subsonic-response": { "status": "failed", "version": "1.16.1",
                        "type": "navidrome", "serverVersion": self.version, "openSubsonic": true,
                        "error": { "code": 10, "message": "missing parameter: 'u'" } }
                }));
            }
            ("POST", "/auth/login") => {
                let body = serde_json::from_slice(&request.body).unwrap_or_default();
                return self.login(&body);
            }
            ("GET", _) => {}
            _ => return ResponseTemplate::new(405),
        }
        let token = request
            .headers
            .get("x-nd-authorization")
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.strip_prefix("Bearer session-of-"));
        let Some(account) = self.accounts.iter().position(|a| Some(&*a.name) == token) else {
            return ResponseTemplate::new(401)
                .set_body_json(json!({ "error": "Not authenticated" }));
        };
        let query: Vec<(String, String)> = request.url.query_pairs().into_owned().collect();
        let number = |name: &str| {
            let value = query.iter().find(|(k, _)| k == name);
            value.and_then(|(_, v)| v.parse().ok()).unwrap_or_default()
        };
        let known = |all: &[Value]| {
            let found: Vec<&Value> = all
                .iter()
                .filter(|one| query.iter().any(|(k, v)| k == "id" && one["id"] == **v))
                .collect();
            ResponseTemplate::new(200)
                .insert_header("x-total-count", found.len().to_string().as_str())
                .set_body_json(found)
        };
        match request.url.path() {
            "/api/scrobble" if !self.version.starts_with("0.63") => {
                self.scrobbles(account, number("_start"), number("_end"))
            }
            "/api/song" if !query.iter().any(|(k, _)| k == "id") => {
                self.track_list(number("_start"), number("_end"))
            }
            "/api/song" => known(&self.songs),
            "/api/artist" => known(&self.artists),
            _ => ResponseTemplate::new(404).set_body_string("404 page not found\n"),
        }
    }
}

struct Responder(Arc<Mutex<PlaysState>>);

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
pub struct NavidromePlaysFake {
    pub server: MockServer,
    state: Arc<Mutex<PlaysState>>,
}

impl NavidromePlaysFake {
    /// Start it with the recorded answers in `dir`: the account `mia` with
    /// password `throwaway-1` and its 10 plays of 5 songs, and `noah` with
    /// the same password and none.
    ///
    /// # Panics
    /// If a fixture is missing or does not parse (test code).
    pub async fn start(dir: &str) -> Self {
        let read = |name: &str| -> Value {
            let text = std::fs::read_to_string(format!("{dir}/{name}.json"))
                .unwrap_or_else(|e| panic!("{dir}/{name}.json: {e}"));
            serde_json::from_str(&text).unwrap_or_else(|e| panic!("{name}.json: {e}"))
        };
        let list = |name: &str| read(name).as_array().cloned().unwrap_or_default();
        let account = |name: &str, plays| PlaysAccount {
            name: name.to_owned(),
            password: "throwaway-1".to_owned(),
            plays,
        };
        let version = &read("rest_ping_no_creds")["subsonic-response"]["serverVersion"];
        let state = Arc::new(Mutex::new(PlaysState {
            version: version.as_str().unwrap_or_default().to_owned(),
            accounts: vec![
                account("mia", list("scrobble")),
                account("noah", Vec::new()),
            ],
            songs: list("song"),
            artists: list("artist"),
            ..PlaysState::default()
        }));
        let server = MockServer::start().await;
        Mock::given(any())
            .respond_with(Responder(Arc::clone(&state)))
            .mount(&server)
            .await;
        Self { server, state }
    }

    /// What it knows and how it behaves.
    pub fn state(&self) -> MutexGuard<'_, PlaysState> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The ID of the song titled `title`.
    ///
    /// # Panics
    /// If there is none (test code).
    #[must_use]
    pub fn song(&self, title: &str) -> String {
        self.state()
            .songs
            .iter()
            .find(|s| s["title"] == title)
            .and_then(|s| s["id"].as_str())
            .unwrap_or_else(|| panic!("no song {title}"))
            .to_owned()
    }

    /// How often `path` was asked for.
    ///
    /// # Panics
    /// If requests are not recorded (test code).
    pub async fn asked(&self, path: &str) -> usize {
        let requests = self.server.received_requests().await;
        let requests = requests.unwrap_or_else(|| panic!("requests are not recorded"));
        requests.iter().filter(|r| r.url.path() == path).count()
    }
}
