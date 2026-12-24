//! From a listening history to follows: which artists a member plays most,
//! matching them with `MusicBrainz` in the background, picking where that is
//! not certain, and following those they ticked. `MusicBrainz` and Lidarr
//! are local fakes with invented artists.
#![allow(clippy::unwrap_used)]

mod common;

use std::sync::atomic::Ordering;

use axum::http::{Method, StatusCode};
use common::heard_artists::{FOLLOWS, LIST, MATCH, MATCHING, World, mbid, world};
use common::media::{Member, put};
use common::services::{delete, patch};
use common::{Req, get, post};
use serde_json::{Value, json};

/// Name and state of every artist, in order.
fn states(list: &Value) -> Vec<(&str, &str)> {
    let artists = list["artists"].as_array().unwrap().iter();
    artists
        .map(|a| (a["name"].as_str().unwrap(), a["state"].as_str().unwrap()))
        .collect()
}

fn candidates(list: &Value, place: usize) -> Vec<&str> {
    let found = list["artists"][place]["candidates"].as_array().unwrap();
    found.iter().map(|c| c["mbid"].as_str().unwrap()).collect()
}

async fn runs(w: &World) -> Vec<(String, String)> {
    sqlx::query_as("SELECT state, report FROM run WHERE kind = 'artists.match' ORDER BY id")
        .fetch_all(w.m.env.app.state.db.pool())
        .await
        .unwrap()
}

async fn count(w: &World, sql: &'static str) -> i64 {
    let (n,): (i64,) = sqlx::query_as(sql)
        .fetch_one(w.m.env.app.state.db.pool())
        .await
        .unwrap();
    n
}

#[tokio::test]
async fn artists_are_matched_where_that_is_certain_and_offered_where_not() {
    let w = world().await;
    let mia = &w.m.mia;
    w.heard(mia, "Sent Along", 90, Some(1)).await;
    w.heard(mia, "Only One", 80, None).await;
    w.heard(mia, "Twins", 70, None).await;
    w.heard(mia, "Nobody Knows", 60, None).await;
    w.heard(mia, "Too Little", 4, None).await;
    w.names.know(
        "only one",
        &[(2, "Only One", 100, None), (3, "Only One More", 80, None)],
    );
    w.names.know(
        "twins",
        &[
            (4, "Twins", 100, Some("Placeholder duo")),
            (5, "TWINS", 60, None),
        ],
    );

    // Nothing is asked before the member asks for it.
    let list = w.list(mia).await;
    w.m.env.drain().await;
    assert_eq!(list["matching"], "idle");
    assert_eq!(
        states(&list),
        [
            ("Sent Along", "matched"),
            ("Only One", "open"),
            ("Twins", "open"),
            ("Nobody Knows", "open"),
        ]
    );
    assert_eq!(w.names.asked(), [""; 0]);

    let res = w.send(mia, post(MATCHING, json!({}))).await;
    assert_eq!(res.status, StatusCode::ACCEPTED, "{}", res.raw);
    assert_eq!(w.list(mia).await["matching"], "running");
    w.m.env.drain().await;
    assert_eq!(w.names.asked(), ["only one", "twins", "nobody knows"]);
    let list = w.list(mia).await;
    assert_eq!(list["matching"], "idle");
    assert_eq!(
        states(&list),
        [
            ("Sent Along", "matched"),
            ("Only One", "matched"),
            ("Twins", "choose"),
            ("Nobody Knows", "notFound"),
        ]
    );
    let only = &list["artists"][1];
    assert_eq!(only["mbid"], mbid(2));
    assert_eq!(only["msHeard"], 80 * 3_600_000);
    assert_eq!(only["plays"], 1);
    assert_eq!(only["following"], false);
    assert_eq!(only["candidates"], json!([]));
    assert_eq!(list["artists"][2]["mbid"], Value::Null);
    assert_eq!(
        list["artists"][2]["candidates"][0],
        json!({ "mbid": mbid(4), "name": "Twins", "disambiguation": "Placeholder duo",
            "country": "AT", "type": "Person" })
    );
    assert_eq!(candidates(&list, 2), [mbid(4), mbid(5)]);

    // Once more: the answers are remembered.
    w.match_artists(mia).await;
    assert_eq!(w.names.asked().len(), 3);

    // The report counts, and names nobody.
    let (state, report) = runs(&w).await.remove(0);
    assert_eq!(state, "succeeded");
    let report: Value = serde_json::from_str(&report).unwrap();
    assert_eq!(report["counters"]["matched"], 1);
    assert_eq!(report["counters"]["unclear"], 2);
    assert!(!report.to_string().contains("Twins"), "{report}");
}

#[tokio::test]
async fn an_outage_pauses_matching_and_loses_nothing() {
    let w = world().await;
    let mia = &w.m.mia;
    for (name, hours, id) in [("First", 90, 1), ("Second", 80, 2), ("Third", 70, 3)] {
        w.heard(mia, name, hours, None).await;
        w.names.know(&name.to_lowercase(), &[(id, name, 100, None)]);
    }
    w.names.fails_after.store(1, Ordering::SeqCst);
    w.match_artists(mia).await;
    let list = w.list(mia).await;
    assert_eq!(list["matching"], "paused");
    let expected = [("First", "matched"), ("Second", "open"), ("Third", "open")];
    assert_eq!(states(&list), expected);
    let (state, report) = runs(&w).await.remove(0);
    assert_eq!(state, "succeeded");
    assert!(report.contains("unmet"), "{report}");

    // Asking again does not cut the pause short.
    w.names.fails_after.store(usize::MAX, Ordering::SeqCst);
    w.match_artists(mia).await;
    assert_eq!(w.names.asked(), ["first"]);

    // The pause is over: only what is left is searched for.
    sqlx::query("UPDATE artist_match_request SET run_after = requested_at")
        .execute(w.m.env.app.state.db.pool())
        .await
        .unwrap();
    w.match_artists(mia).await;
    assert_eq!(w.names.asked(), ["first", "second", "third"]);
    let list = w.list(mia).await;
    assert_eq!(list["matching"], "idle");
    assert!(states(&list).iter().all(|(_, state)| *state == "matched"));
}

#[tokio::test]
async fn one_refused_name_holds_up_nobody_but_several_in_a_row_do() {
    let w = world().await;
    let mia = &w.m.mia;
    for (name, hours) in [("A1", 90), ("A2", 80), ("A3", 70), ("A4", 60)] {
        w.heard(mia, name, hours, None).await;
    }
    w.names.refuses.store(true, Ordering::SeqCst);
    w.match_artists(mia).await;
    assert_eq!(w.names.asked(), ["a1", "a2", "a3"]);
    assert_eq!(w.list(mia).await["matching"], "paused");

    // The next run starts with the name behind them.
    sqlx::query("UPDATE artist_match_request SET run_after = requested_at")
        .execute(w.m.env.app.state.db.pool())
        .await
        .unwrap();
    w.match_artists(mia).await;
    assert_eq!(w.names.asked()[3..], ["a4", "a1", "a2"]);

    // After a day of that Starr stops trying by itself.
    sqlx::query(
        "UPDATE artist_match_request
         SET run_after = '2026-01-01T00:00:00.000Z', requested_at = '2026-01-01T00:00:00.000Z'",
    )
    .execute(w.m.env.app.state.db.pool())
    .await
    .unwrap();
    starr_worker::heard_artists::enqueue(&w.m.env.app.state.db)
        .await
        .unwrap();
    w.m.env.drain().await;
    assert_eq!(w.names.asked().len(), 6);
    assert_eq!(w.list(mia).await["matching"], "idle");

    // With only one of them left it is about the name.
    sqlx::query("DELETE FROM play WHERE ms_heard < 85 * 3600000")
        .execute(w.m.env.app.state.db.pool())
        .await
        .unwrap();
    w.match_artists(mia).await;
    let list = w.list(mia).await;
    assert_eq!(list["matching"], "idle");
    assert_eq!(states(&list), [("A1", "open")]);
}

#[tokio::test]
async fn the_member_decides_where_it_is_not_certain() {
    let w = world().await;
    let mia = &w.m.mia;
    w.heard(mia, "Sent Along", 90, Some(1)).await;
    w.heard(mia, "Twins", 70, None).await;
    let twins = [(4, "Twins", 100, None), (5, "Twins", 60, None)];
    w.names.know("twins", &twins);
    // Before the search nobody is on offer.
    let res = w.pick(mia, "Twins", Some(mbid(4))).await;
    assert_eq!(res.status, StatusCode::CONFLICT, "{}", res.raw);
    assert_eq!(res.code(), "plays.artist_not_offered");
    w.match_artists(mia).await;

    for (name, id, status) in [
        ("Twins", mbid(9), StatusCode::CONFLICT),
        ("Twins", "x".to_owned(), StatusCode::CONFLICT),
        ("Sent Along", mbid(4), StatusCode::CONFLICT),
        ("Stranger", mbid(4), StatusCode::NOT_FOUND),
    ] {
        let res = w.pick(mia, name, Some(id)).await;
        assert_eq!(res.status, status, "{name}: {}", res.raw);
    }
    // Leaving the answer out is not "none of these".
    let res = w.send(mia, put(MATCH, json!({ "name": "Twins" }))).await;
    assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", res.raw);

    let res = w.pick(mia, "twins", Some(mbid(5))).await;
    assert_eq!(res.status, StatusCode::NO_CONTENT, "{}", res.raw);
    assert_eq!(w.list(mia).await["artists"][1]["mbid"], mbid(5));

    // "None of these" goes for every artist, and can be taken back.
    for (place, name, back) in [(0, "Sent Along", 1), (1, "Twins", 4)] {
        let res = w.pick(mia, name, None).await;
        assert_eq!(res.status, StatusCode::NO_CONTENT, "{}", res.raw);
        w.match_artists(mia).await;
        let list = w.list(mia).await;
        assert_eq!(list["artists"][place]["state"], "dismissed");
        assert!(candidates(&list, place).contains(&&*mbid(back)), "{list}");
        w.pick(mia, name, Some(mbid(back))).await;
        assert_eq!(w.list(mia).await["artists"][place]["mbid"], mbid(back));
    }
}

#[tokio::test]
async fn ticked_artists_are_followed_once_and_only_from_the_own_list() {
    let w = world().await;
    let (mia, noah) = (&w.m.mia, &w.noah);
    w.heard(mia, "One", 90, Some(1)).await;
    w.heard(mia, "Two", 80, Some(2)).await;
    // Another name for the same artist.
    w.heard(mia, "The Two", 70, Some(2)).await;
    w.heard(mia, "Unclear", 60, None).await;
    w.heard(noah, "Three", 90, Some(3)).await;
    w.names.know(
        "unclear",
        &[(4, "Unclear", 100, None), (5, "Unclear", 99, None)],
    );
    w.match_artists(mia).await;
    let one = json!({ "kind": "artist", "titleId": mbid(1), "name": "One" });
    let res = w.send(mia, post("/api/v1/follows", one)).await;
    assert_eq!(res.status, StatusCode::CREATED, "{}", res.raw);

    // Noah's artist, one of two candidates, and no ID: nobody is followed.
    for wrong in [mbid(3), mbid(4), "x".to_owned()] {
        let res = w.follow(mia, &[mbid(2), wrong]).await;
        assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", res.raw);
        assert_eq!(res.code(), "plays.artist_not_matched");
    }
    assert_eq!(count(&w, "SELECT COUNT(*) FROM follow").await, 1);

    let asked = w.names.asked().len();
    let res = w.follow(mia, &[mbid(1), mbid(2), mbid(2)]).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    assert_eq!(res.body, json!({ "created": 1, "alreadyFollowing": 1 }));
    assert_eq!(w.names.asked().len(), asked);
    for kind in ["follows.record", "follows.check"] {
        let queued: (i64,) = sqlx::query_as("SELECT COUNT(*) FROM job WHERE kind = ?")
            .bind(kind)
            .fetch_one(w.m.env.app.state.db.pool())
            .await
            .unwrap();
        assert_eq!(queued.0, 1, "{kind}");
    }
    let follows = w.send(mia, get("/api/v1/follows")).await.body;
    let two = follows
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["titleId"] == mbid(2))
        .unwrap();
    assert_eq!(two["title"], "Two");
    let cutoff = w.m.env.app.clock.now().date_naive() - chrono::TimeDelta::days(31);
    assert_eq!(two["knownThrough"], cutoff.to_string());
    let list = w.list(mia).await;
    let following: Vec<_> = list["artists"].as_array().unwrap().iter().collect();
    let following: Vec<_> = following.iter().map(|a| a["following"].as_bool()).collect();
    assert_eq!(following, [Some(true), Some(true), Some(true), Some(false)]);

    let res = w.follow(mia, &[mbid(1), mbid(2)]).await;
    assert_eq!(res.body, json!({ "created": 0, "alreadyFollowing": 2 }));
    assert_eq!(count(&w, "SELECT COUNT(*) FROM follow").await, 2);

    // The audit log counts them and names nobody.
    let audit: Vec<(Option<String>, String)> = sqlx::query_as(
        "SELECT target, details FROM audit_log WHERE action = 'follow.create_heard'",
    )
    .fetch_all(w.m.env.app.state.db.pool())
    .await
    .unwrap();
    assert_eq!(audit, [(None, r#"{"artistsFollowed":1}"#.to_owned())]);
}

#[tokio::test]
async fn deleting_the_plays_deletes_the_matches_and_ends_the_search() {
    let w = world().await;
    let mia = &w.m.mia;
    w.heard(mia, "Twins", 70, None).await;
    let twins = [(4, "Twins", 100, None), (5, "Twins", 60, None)];
    w.names.know("twins", &twins);
    w.match_artists(mia).await;
    w.pick(mia, "Twins", Some(mbid(4))).await;
    w.heard(mia, "Later", 60, None).await;
    w.send(mia, post(MATCHING, json!({}))).await;
    let res = w.send(mia, delete("/api/v1/me/plays")).await;
    assert_eq!(res.status, StatusCode::NO_CONTENT, "{}", res.raw);
    w.m.env.drain().await;
    assert_eq!(w.names.asked(), ["twins"]);
    assert_eq!(count(&w, "SELECT COUNT(*) FROM artist_match").await, 0);
    let list = w.list(mia).await;
    assert_eq!(list, json!({ "matching": "idle", "artists": [] }));
}

#[tokio::test]
async fn a_search_for_one_member_shows_nothing_to_another() {
    let w = world().await;
    let (mia, noah) = (&w.m.mia, &w.noah);
    for who in [mia, noah] {
        w.heard(who, "Twins", 70, None).await;
        w.heard(who, "Nobody", 60, None).await;
    }
    w.names
        .know("twins", &[(4, "Twins", 100, None), (5, "Twins", 60, None)]);
    w.match_artists(mia).await;
    let answered = [("Twins", "choose"), ("Nobody", "notFound")];
    assert_eq!(states(&w.list(mia).await), answered);
    assert_eq!(
        states(&w.list(noah).await),
        [("Twins", "open"), ("Nobody", "open")]
    );
    w.pick(noah, "Twins", None).await;
    assert_eq!(candidates(&w.list(noah).await, 0), [""; 0]);

    // Their own search is answered from memory, also for two at once.
    w.send(mia, post(MATCHING, json!({}))).await;
    w.match_artists(noah).await;
    assert_eq!(w.names.asked(), ["twins", "nobody"]);
    assert_eq!(states(&w.list(noah).await)[1], ("Nobody", "notFound"));
    for who in [mia, noah] {
        assert_eq!(w.list(who).await["matching"], "idle");
    }
}

#[tokio::test]
async fn without_a_catalog_matching_waits_and_the_list_stays() {
    let w = world().await;
    let mia = &w.m.mia;
    w.heard(mia, "Sent Along", 90, Some(1)).await;
    w.heard(mia, "Open", 80, None).await;
    w.send(mia, post(MATCHING, json!({}))).await;
    // The service is gone before the job runs.
    sqlx::query(
        "UPDATE service_instance SET adapter_type = 'gone' WHERE adapter_type = 'musicbrainz'",
    )
    .execute(w.m.env.app.state.db.pool())
    .await
    .unwrap();
    w.m.env.drain().await;
    let list = w.list(mia).await;
    assert_eq!(list["matching"], "paused");
    assert_eq!(states(&list), [("Sent Along", "matched"), ("Open", "open")]);
    assert_eq!(w.names.asked(), [""; 0]);
}

#[tokio::test]
async fn no_further_name_goes_out_once_the_plays_are_deleted() {
    let w = world().await;
    let mia = &w.m.mia;
    for (name, hours, id) in [("First", 90, 1), ("Second", 80, 2)] {
        w.heard(mia, name, hours, None).await;
        w.names.know(&name.to_lowercase(), &[(id, name, 100, None)]);
    }
    // While the first name is matched, the plays are deleted.
    sqlx::query(
        "CREATE TRIGGER deleted AFTER INSERT ON artist_match
         BEGIN DELETE FROM artist_match_request; END",
    )
    .execute(w.m.env.app.state.db.pool())
    .await
    .unwrap();
    w.match_artists(mia).await;
    assert_eq!(w.names.asked(), ["first"]);
}

#[tokio::test]
async fn matching_and_following_need_music() {
    let w = world().await;
    let mia = &w.m.mia;
    w.heard(mia, "One", 90, Some(1)).await;
    let both = async |status: StatusCode, code: &str| {
        for req in [
            post(MATCHING, json!({})),
            post(FOLLOWS, json!({ "mbids": [mbid(1)] })),
        ] {
            let res = w.send(mia, req).await;
            assert_eq!(res.status, status, "{}", res.raw);
            assert_eq!(res.code(), code);
        }
    };
    let music = |on: bool| patch("/api/v1/categories/music", json!({ "enabled": on }));
    w.m.admin(music(false)).await;
    both(StatusCode::CONFLICT, "requests.category_not_ready").await;
    w.m.admin(music(true)).await;
    let entitlements = format!("/api/v1/members/{}/entitlements", mia.id);
    let none = json!({ "entitlements": [
        { "category": "music", "enabled": false, "requestMode": "approval" }] });
    w.m.admin(put(&entitlements, none)).await;
    both(StatusCode::UNPROCESSABLE_ENTITY, "requests.not_entitled").await;
    // What they played stays theirs to see.
    assert_eq!(states(&w.list(mia).await), [("One", "matched")]);
    assert_eq!(count(&w, "SELECT COUNT(*) FROM follow").await, 0);
}

fn requests() -> [Req; 4] {
    [
        get(LIST),
        post(MATCHING, json!({})),
        put(MATCH, json!({ "name": "One", "mbid": null })),
        post(FOLLOWS, json!({ "mbids": [mbid(1)] })),
    ]
}

#[tokio::test]
async fn nobody_else_sees_or_changes_a_members_artists() {
    let w = world().await;
    let mia = Member {
        id: w.m.mia.id,
        cookie: w.m.mia.cookie.clone(),
    };
    w.heard(&mia, "One", 90, Some(1)).await;
    for req in requests() {
        let res = w.m.admin(req).await;
        assert_eq!(res.status, StatusCode::FORBIDDEN, "{}", res.raw);
        assert_eq!(res.code(), "auth.forbidden");
    }
    // Noah has a list of his own: Mia's artist is not in it.
    assert_eq!(w.list(&w.noah).await["artists"], json!([]));
    let res = w.pick(&w.noah, "One", None).await;
    assert_eq!(res.status, StatusCode::NOT_FOUND, "{}", res.raw);
    let res = w.follow(&w.noah, &[mbid(1)]).await;
    assert_eq!(res.code(), "plays.artist_not_matched");
    assert_eq!(states(&w.list(&mia).await), [("One", "matched")]);

    // In the view of the member they are linked to, the admin is that member.
    let link = json!({ "memberId": mia.id, "memberPassword": "a long enough password" });
    let link = Req::new(Method::PUT, "/api/v1/auth/linked-member", Some(link));
    let res = w.m.admin(link).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.raw);
    for req in requests() {
        assert_eq!(w.m.admin(req).await.status, StatusCode::FORBIDDEN);
    }
    let res = w.m.admin(post("/api/v1/auth/switch", json!({}))).await;
    let view = Member {
        id: mia.id,
        cookie: res.session_cookie().unwrap(),
    };
    assert_eq!(states(&w.list(&view).await), [("One", "matched")]);
    let res = w.follow(&view, &[mbid(1)]).await;
    assert_eq!(res.body["created"], 1, "{}", res.raw);
    let audit = w.m.env.app.state.db.recent_audit(1).await.unwrap();
    assert_eq!(audit[0].action, "follow.create_heard");
    let details = audit[0].details.as_deref().unwrap();
    assert!(details.contains(r#""viaAdmin":"root""#), "{details}");
}
