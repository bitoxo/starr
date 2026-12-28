//! A `MusicBrainz` and a Deezer whose albums a test decides, for albums
//! members miss. Placeholder artists and titles only.

use std::sync::{Arc, Mutex, MutexGuard};

use axum::http::StatusCode;
use serde_json::{Value, json};
use wiremock::matchers::{header, path_regex};
use wiremock::{Mock, MockServer, Request, Respond, ResponseTemplate};

use super::media::{Member, member, put};
use super::music::{Music, music_at_wall_clock};
use super::navidrome::{FakeNavidrome, ND_PASSWORD, ND_USER, fake_navidrome};
use super::{Req, TestResponse, get, post};

pub const ARTIST: &str = "00000000-0000-4000-8000-0000000000a1";
pub const ARTIST_NAME: &str = "The Placeholders";
pub const SOMEONE_ELSE: &str = "00000000-0000-4000-8000-0000000000a2";
/// The artists at Deezer.
pub const DEEZER_ARTIST: u64 = 501;
pub const DEEZER_STRANGER: u64 = 502;

/// The MBID of album `n`; its one release is `release(n)`.
pub fn album(n: u8) -> String {
    format!("00000000-0000-4000-8000-0000000001{n:02x}")
}

pub fn release(n: u8) -> String {
    format!("00000000-0000-4000-8000-0000000002{n:02x}")
}

#[derive(Clone)]
pub struct MbAlbum {
    pub n: u8,
    pub title: String,
    pub artist: &'static str,
    pub primary: &'static str,
    pub secondary: Vec<&'static str>,
    pub date: String,
    pub barcode: Option<&'static str>,
    pub deezer: Option<u64>,
}

impl MbAlbum {
    pub fn new(n: u8, title: &str) -> Self {
        Self {
            n,
            title: title.to_owned(),
            artist: ARTIST,
            primary: "Album",
            secondary: Vec::new(),
            date: "2020-05".to_owned(),
            barcode: None,
            deezer: None,
        }
    }

    fn json(&self) -> Value {
        json!({
            "id": album(self.n), "title": self.title, "first-release-date": self.date,
            "primary-type": self.primary, "secondary-types": self.secondary, "score": 100,
            "artist-credit": [{ "name": name(self.artist), "joinphrase": "",
                "artist": { "id": self.artist, "name": name(self.artist),
                            "sort-name": name(self.artist), "disambiguation": "" } }],
            "releases": [{ "id": release(self.n), "title": self.title, "status": "Official",
                           "date": self.date }],
            "genres": [],
        })
    }
}

fn name(artist: &str) -> &'static str {
    if artist == ARTIST {
        ARTIST_NAME
    } else {
        "Someone Else"
    }
}

/// What `MusicBrainz` and Deezer have, and whether they answer.
#[derive(Default)]
pub struct Catalogs {
    pub albums: Vec<MbAlbum>,
    /// Deezer's albums: id, title, UPC, artist.
    pub deezer: Vec<(u64, String, String, u64)>,
    pub mb_down: bool,
    pub deezer_down: bool,
    /// The album `MusicBrainz` lists no release of, so that nobody knows how
    /// many tracks it has.
    pub uncounted: Option<u8>,
    /// Deezer takes the question and does not answer.
    pub deezer_hangs: bool,
    /// How often Deezer was asked for an album.
    pub deezer_asked: u32,
    /// `MusicBrainz` answers for the first album with the second.
    pub merged: Option<(u8, u8)>,
    /// The queries `MusicBrainz` was sent.
    pub searched: Vec<String>,
}

#[derive(Clone, Default)]
pub struct World(Arc<Mutex<Catalogs>>);

impl World {
    pub fn state(&self) -> MutexGuard<'_, Catalogs> {
        self.0.lock().unwrap()
    }
}

/// What `MusicBrainz` knows by the links `resources`: one of them is
/// answered alone, several as a list.
fn linked(world: &Catalogs, resources: &[&str]) -> ResponseTemplate {
    let urls: Vec<Value> = resources
        .iter()
        .filter_map(|url| {
            let id: u64 = url.rsplit('/').next()?.parse().ok()?;
            let relations: Vec<Value> = if url.contains("/artist/") {
                (id == DEEZER_ARTIST)
                    .then(|| json!({ "artist": { "id": ARTIST } }))
                    .into_iter()
                    .collect()
            } else {
                let albums = world.albums.iter().filter(|a| a.deezer == Some(id));
                albums
                    .map(|a| json!({ "release": { "id": release(a.n) } }))
                    .collect()
            };
            (!relations.is_empty()).then(|| json!({ "resource": url, "relations": relations }))
        })
        .collect();
    match urls.as_slice() {
        [] => ResponseTemplate::new(404).set_body_json(json!({ "error": "Not Found" })),
        [one] if resources.len() == 1 => ResponseTemplate::new(200).set_body_json(one),
        urls => ResponseTemplate::new(200).set_body_json(json!({ "urls": urls })),
    }
}

impl Catalogs {
    fn album_now(&self, id: &str) -> Option<&MbAlbum> {
        let asked = self.albums.iter().find(|a| album(a.n) == id)?;
        let now = self.merged.filter(|(old, _)| *old == asked.n);
        let n = now.map_or(asked.n, |(_, new)| new);
        self.albums.iter().find(|a| a.n == n)
    }
}

struct FakeMb(World);

impl Respond for FakeMb {
    fn respond(&self, request: &Request) -> ResponseTemplate {
        let mut world = self.0.state();
        if world.mb_down {
            return ResponseTemplate::new(500);
        }
        let params: Vec<(String, String)> = request
            .url
            .query_pairs()
            .map(|(k, v)| (k.into_owned(), v.into_owned()))
            .collect();
        let param = |name: &str| {
            params
                .iter()
                .find(|(k, _)| k == name)
                .map(|(_, v)| v.clone())
        };
        let query = param("query");
        world.searched.extend(query.clone());
        let ok = |body: Value| ResponseTemplate::new(200).set_body_json(body);
        let parts: Vec<&str> = request.url.path().split('/').skip(3).collect();
        match (parts.as_slice(), query) {
            (["url"], _) => {
                let resources: Vec<&str> = params
                    .iter()
                    .filter(|(k, _)| k == "resource")
                    .map(|(_, url)| url.as_str())
                    .collect();
                linked(&world, &resources)
            }
            (["release"], Some(query)) => {
                let found: Vec<Value> = world
                    .albums
                    .iter()
                    .filter(|a| a.barcode.is_some_and(|b| query.contains(b)))
                    .map(|a| {
                        json!({ "id": release(a.n), "title": a.title, "barcode": a.barcode,
                                "release-group": { "id": album(a.n) } })
                    })
                    .collect();
                ok(json!({ "count": found.len(), "offset": 0, "releases": found }))
            }
            (["release", id], _) => match world.albums.iter().find(|a| release(a.n) == *id) {
                Some(a) => ok(json!({
                    "id": id, "title": a.title, "release-group": { "id": album(a.n) },
                    "media": [{ "position": 1, "track-count": 5, "tracks": [] }],
                })),
                None => ResponseTemplate::new(404),
            },
            (["release-group"], query) => {
                let query = query.unwrap_or_default();
                let words = query
                    .split_once("releasegroup:(")
                    .map(|(_, w)| w.trim_end_matches(')').to_owned());
                let artist = param("artist").unwrap_or(query);
                let found: Vec<Value> = world
                    .albums
                    .iter()
                    .filter(|a| artist.contains(a.artist))
                    .filter(|a| {
                        words.as_ref().is_none_or(|words| {
                            let title = a.title.to_lowercase();
                            words
                                .split(' ')
                                .any(|w| title.split(' ').any(|t| t.contains(w)))
                        })
                    })
                    .map(MbAlbum::json)
                    .collect();
                ok(json!({ "count": found.len(), "offset": 0, "release-groups": found }))
            }
            (["release-group", id], _) => match world.album_now(id) {
                Some(a) => {
                    let mut album = a.json();
                    if world.uncounted == Some(a.n) {
                        album["releases"] = json!([]);
                    }
                    ok(album)
                }
                None => ResponseTemplate::new(404),
            },
            (["artist"], Some(_)) => ok(json!({ "count": 1, "offset": 0, "artists": [
                { "id": ARTIST, "score": 100, "name": ARTIST_NAME, "sort-name": ARTIST_NAME,
                  "country": "AT", "type": "Group", "disambiguation": "placeholder" },
            ] })),
            (["artist", id], _) if [ARTIST, SOMEONE_ELSE].contains(id) => ok(json!({
                "id": id, "name": name(id), "sort-name": name(id), "genres": [],
            })),
            _ => ResponseTemplate::new(404),
        }
    }
}

struct FakeDeezer(World);

impl Respond for FakeDeezer {
    fn respond(&self, request: &Request) -> ResponseTemplate {
        let mut world = self.0.state();
        if request.url.path().starts_with("/album/") {
            world.deezer_asked += 1;
        }
        if world.deezer_down {
            return ResponseTemplate::new(500);
        }
        if world.deezer_hangs {
            return ResponseTemplate::new(200).set_delay(std::time::Duration::from_secs(60));
        }
        let id = request
            .url
            .path()
            .strip_prefix("/album/")
            .and_then(|id| id.parse::<u64>().ok());
        let found = world.deezer.iter().find(|(known, ..)| Some(*known) == id);
        ResponseTemplate::new(200).set_body_json(match found {
            Some((id, title, upc, artist)) => json!({
                "id": id, "title": title, "upc": upc, "record_type": "ep", "nb_tracks": 5,
                "release_date": "1987-03-14", "label": "Placeholder Records",
                "artist": { "id": artist, "name": DEEZER_NAME },
                "contributors": [{ "id": artist, "name": DEEZER_NAME, "role": "Main" }],
            }),
            None => json!({ "error": { "type": "DataException", "message": "no data",
                                       "code": 800 } }),
        })
    }
}

/// How Deezer spells the artist: found in no table afterwards.
pub const DEEZER_NAME: &str = "Theplaceholdersatdeezer";

pub struct Setup {
    pub m: Music,
    pub noah: Member,
    pub world: World,
    pub navidrome: FakeNavidrome,
    pub deezer_service: i64,
    _servers: [MockServer; 2],
}

/// The wishlist as the source of music, a music server (fake Navidrome),
/// and Deezer next to `MusicBrainz`. The category hides everything but
/// albums and EPs. Mia requests with approval, Noah automatically.
pub async fn setup() -> Setup {
    let m = music_at_wall_clock(Some(json!({ "releaseTypes": ["album", "ep"] }))).await;
    let world = World::default();
    let agent = || header("user-agent", starr_adapter_kit::USER_AGENT);
    Mock::given(path_regex(
        r"^/ws/2/(url|release|release-group|artist)(/|$)",
    ))
    .and(agent())
    .respond_with(FakeMb(world.clone()))
    .with_priority(1)
    .mount(&m.mb)
    .await;
    let deezer = MockServer::start().await;
    Mock::given(agent())
        .respond_with(FakeDeezer(world.clone()))
        .mount(&deezer)
        .await;
    let (navidrome, navidrome_server) = fake_navidrome().await;
    let mut ids = Vec::new();
    for (kind, body) in [
        (
            "consume",
            json!({ "adapterType": "navidrome", "name": "Navidrome",
                    "baseUrl": navidrome_server.uri(), "username": ND_USER,
                    "password": ND_PASSWORD }),
        ),
        (
            "catalog",
            json!({ "adapterType": "deezer", "name": "Deezer", "baseUrl": deezer.uri(),
                    "termsAccepted": true }),
        ),
    ] {
        let res = m.admin(post("/api/v1/services", body)).await;
        assert_eq!(res.status, StatusCode::ACCEPTED, "{}", res.raw);
        let id = res.body["service"]["id"].as_i64().unwrap();
        let role = json!({ "kind": kind, "serviceId": id });
        let res = m.admin(post("/api/v1/categories/music/roles", role)).await;
        assert_eq!(res.status, StatusCode::CREATED, "{}", res.raw);
        ids.push(id);
    }
    let res = m
        .admin(put("/api/v1/categories/music/source/wishlist", json!({})))
        .await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    m.env.drain().await;
    let auto = json!([{ "category": "music", "enabled": true, "requestMode": "auto" }]);
    let noah = member(&m.env, "noah", auto).await;
    Setup {
        m,
        noah,
        world,
        navidrome,
        deezer_service: ids[1],
        _servers: [deezer, navidrome_server],
    }
}

impl Setup {
    pub async fn admin(&self, req: Req) -> TestResponse {
        self.m.admin(req).await
    }

    pub async fn as_member(&self, who: &Member, req: Req) -> TestResponse {
        req.cookie(&who.cookie).send(&self.m.env.app).await
    }

    /// Note an album; the note's number.
    pub async fn note(&self, who: &Member, mut body: Value) -> i64 {
        body["artistId"] = json!(ARTIST);
        let res = self.as_member(who, post(NOTES, body)).await;
        assert_eq!(res.status, StatusCode::CREATED, "{}", res.raw);
        res.body["id"].as_i64().unwrap()
    }

    /// `who`'s notes: number and state.
    pub async fn notes(&self, who: &Member) -> Vec<(i64, String)> {
        let res = self.as_member(who, get(NOTES)).await;
        assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
        let state = |n: &Value| n["state"].as_str().unwrap().to_owned();
        res.body
            .as_array()
            .unwrap()
            .iter()
            .map(|n| (n["id"].as_i64().unwrap(), state(n)))
            .collect()
    }

    pub async fn admin_note(&self, id: i64) -> Value {
        let res = self.admin(get(ADMIN_NOTES)).await;
        assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
        res.body["notes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|n| n["id"] == id)
            .unwrap_or_else(|| panic!("no note {id}: {}", res.raw))
            .clone()
    }

    pub async fn sql(&self, sql: &'static str) {
        sqlx::raw_sql(sql)
            .execute(self.m.env.app.state.db.pool())
            .await
            .unwrap();
    }

    pub async fn count(&self, sql: &'static str) -> i64 {
        let (n,): (i64,) = sqlx::query_as(sql)
            .fetch_one(self.m.env.app.state.db.pool())
            .await
            .unwrap();
        n
    }

    /// Look for every note now, whenever it was due. The run's report.
    pub async fn check(&self) -> Value {
        self.sql("UPDATE album_entry SET next_check_at = '2026-01-01T00:00:00.000Z'")
            .await;
        self.run("album-notes.check").await
    }

    pub async fn run(&self, kind: &str) -> Value {
        let res = self
            .admin(post(&format!("/api/v1/jobs/{kind}/trigger"), json!({})))
            .await;
        assert_eq!(res.status, StatusCode::ACCEPTED, "{}", res.raw);
        self.m.env.drain().await;
        let runs = self.admin(get(&format!("/api/v1/runs?kind={kind}"))).await;
        let id = runs.body["runs"][0]["id"].as_i64().unwrap();
        let run = self.admin(get(&format!("/api/v1/runs/{id}"))).await;
        assert_eq!(run.status, StatusCode::OK, "{}", run.raw);
        run.body
    }

    /// The albums `who` has requested, by title.
    pub async fn requested(&self, who: &Member) -> Vec<String> {
        let res = self.as_member(who, get("/api/v1/requests")).await;
        assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
        let mut albums: Vec<String> = self
            .world
            .state()
            .albums
            .iter()
            .filter(|a| res.raw.contains(&album(a.n)))
            .map(|a| a.title.clone())
            .collect();
        albums.sort();
        albums
    }
}

pub const NOTES: &str = "/api/v1/album-notes";
pub const ADMIN_NOTES: &str = "/api/v1/admin/album-notes";
