//! A household whose members have a listening history and may follow artists,
//! with a `MusicBrainz` that knows invented artists. Nothing real is
//! contacted.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use axum::http::StatusCode;
use chrono::TimeDelta;
use serde_json::{Value, json};
use wiremock::matchers::path;
use wiremock::{Mock, MockServer, Request, Respond, ResponseTemplate};

use super::lidarr::fake_lidarr;
use super::media::{Member, member, put};
use super::music::{Music, music_at_wall_clock};
use super::services::API_KEY;
use super::{Req, TestResponse, get, post};

pub const LIST: &str = "/api/v1/me/plays/artists";
pub const MATCHING: &str = "/api/v1/me/plays/artists/matching";
pub const MATCH: &str = "/api/v1/me/plays/artists/match";
pub const FOLLOWS: &str = "/api/v1/me/plays/artists/follows";

/// The MBID of the `n`-th invented artist.
pub fn mbid(n: u8) -> String {
    format!("00000000-0000-4000-8000-0000000000{n:02x}")
}

/// The artist search: what each name finds, and how the server is doing.
#[derive(Clone, Default)]
pub struct Names {
    known: Arc<Mutex<Vec<(String, Value)>>>,
    pub asked: Arc<Mutex<Vec<String>>>,
    /// Answers with an error once so many names were asked for.
    pub fails_after: Arc<AtomicUsize>,
    /// Quotes the name in the error.
    pub refuses: Arc<AtomicBool>,
}

impl Names {
    /// `name`, in lower case, finds artists: MBID, name, score and what else
    /// is known.
    pub fn know(&self, name: &str, artists: &[(u8, &str, u8, Option<&str>)]) {
        let artists: Vec<Value> = artists
            .iter()
            .map(|(id, name, score, disambiguation)| {
                json!({ "id": mbid(*id), "name": name, "score": score, "type": "Person",
                    "country": "AT", "disambiguation": disambiguation })
            })
            .collect();
        self.known
            .lock()
            .unwrap()
            .push((name.to_owned(), json!(artists)));
    }

    pub fn asked(&self) -> Vec<String> {
        self.asked.lock().unwrap().clone()
    }
}

impl Respond for Names {
    fn respond(&self, request: &Request) -> ResponseTemplate {
        let mut query = request.url.query_pairs();
        let name = query.find(|(key, _)| key == "query").unwrap().1;
        let name = name.replace('\\', "");
        let mut asked = self.asked.lock().unwrap();
        if asked.len() >= self.fails_after.load(Ordering::SeqCst) {
            return ResponseTemplate::new(500).set_body_string(format!("no answer for {name}"));
        }
        asked.push(name.clone());
        if self.refuses.load(Ordering::SeqCst) {
            return ResponseTemplate::new(400).set_body_string(format!("cannot parse {name}"));
        }
        let known = self.known.lock().unwrap();
        let found = known.iter().find(|(known, _)| *known == name);
        let artists = found.map_or_else(|| json!([]), |(_, artists)| artists.clone());
        ResponseTemplate::new(200)
            .set_body_json(json!({ "count": 1, "offset": 0, "artists": artists }))
    }
}

pub struct World {
    pub m: Music,
    pub noah: Member,
    pub names: Names,
    _lidarr: MockServer,
}

/// Mia and Noah are entitled to music, which takes requests.
pub async fn world() -> World {
    let m = music_at_wall_clock(Some(json!({
        "releaseTypes": ["album", "ep"], "excludedSecondaryTypes": ["live"],
    })))
    .await;
    let (_, server) = fake_lidarr().await;
    let res = m
        .admin(post(
            "/api/v1/services",
            json!({ "adapterType": "lidarr", "name": "Lidarr", "baseUrl": server.uri(), "apiKey": API_KEY }),
        ))
        .await;
    let lidarr = res.body["service"]["id"].as_i64().unwrap();
    m.env.drain().await;
    let source = json!({ "serviceId": lidarr });
    m.admin(put("/api/v1/categories/music/source", source))
        .await;
    let refresh = format!("/api/v1/services/{lidarr}/source-lists/refresh");
    m.admin(post(&refresh, json!({}))).await;
    m.env.drain().await;
    let res = m
        .admin(put(
            "/api/v1/categories/music/source/settings",
            json!({ "qualityProfileId": 2, "metadataProfileId": 1, "rootFolderPath": "/music" }),
        ))
        .await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    let noah = member(
        &m.env,
        "noah",
        json!([{ "category": "music", "enabled": true, "requestMode": "auto" }]),
    )
    .await;
    let names = Names::default();
    names.fails_after.store(usize::MAX, Ordering::SeqCst);
    Mock::given(path("/ws/2/artist"))
        .respond_with(names.clone())
        .with_priority(1)
        .mount(&m.mb)
        .await;
    World {
        m,
        noah,
        names,
        _lidarr: server,
    }
}

impl World {
    /// `who` heard `artist` for so many hours, a while ago. The plays came
    /// with the MBID, if any.
    pub async fn heard(&self, who: &Member, artist: &str, hours: i64, id: Option<u8>) {
        let db = self.m.env.app.state.db.pool();
        let (song,): (i64,) = sqlx::query_as(
            "INSERT INTO song (artist, title, artist_names, artist_mbids)
             VALUES (?1, 'Page ' || (SELECT COUNT(*) FROM song),
                 iif(?2 IS NULL, NULL, json_array(?1)), iif(?2 IS NULL, NULL, json_array(?2)))
             RETURNING id",
        )
        .bind(artist)
        .bind(id.map(mbid))
        .fetch_one(db)
        .await
        .unwrap();
        let at = self.m.env.app.clock.now() - TimeDelta::days(3000);
        sqlx::query(
            "INSERT INTO play (member_id, played_at, song_id, source, ms_heard)
             VALUES (?, ?, ?, 2, ?)",
        )
        .bind(who.id)
        .bind(at.timestamp())
        .bind(song)
        .bind(hours * 3_600_000)
        .execute(db)
        .await
        .unwrap();
        sqlx::query("UPDATE member SET play_count = play_count + 1 WHERE id = ?")
            .bind(who.id)
            .execute(db)
            .await
            .unwrap();
    }

    pub async fn send(&self, who: &Member, req: Req) -> TestResponse {
        req.cookie(&who.cookie).send(&self.m.env.app).await
    }

    pub async fn list(&self, who: &Member) -> Value {
        let res = self.send(who, get(LIST)).await;
        assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
        res.body
    }

    /// Ask for matching and run what is queued.
    pub async fn match_artists(&self, who: &Member) {
        let res = self.send(who, post(MATCHING, json!({}))).await;
        assert_eq!(res.status, StatusCode::ACCEPTED, "{}", res.raw);
        self.m.env.drain().await;
    }

    pub async fn pick(&self, who: &Member, name: &str, id: Option<String>) -> TestResponse {
        self.send(who, put(MATCH, json!({ "name": name, "mbid": id })))
            .await
    }

    pub async fn follow(&self, who: &Member, ids: &[String]) -> TestResponse {
        self.send(who, post(FOLLOWS, json!({ "mbids": ids }))).await
    }
}
