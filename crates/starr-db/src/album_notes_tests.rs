#![allow(clippy::unwrap_used)]

use chrono::TimeDelta;
use starr_core::adapters::SecretClass;
use starr_core::members::{Category, Entitlement, RequestMode};
use starr_core::quotas::Quota;

use super::*;
use crate::members::NewMember;
use crate::requests::{Actor, EventTrigger, NewRequest, RequestFollow, SourceTarget, Unit};
use crate::services::{NewServiceInstance, StoredCredential};
use crate::test_support::{t0, write_as_newer_release};

const ARTIST: Uuid = Uuid::from_u128(0xa1);
const ALBUM: Uuid = Uuid::from_u128(0xb1);
const OTHER: Uuid = Uuid::from_u128(0xb2);

const JOB: Actor<'static> = Actor {
    trigger: EventTrigger::System,
    name: "album-notes.check",
};

struct Fixture {
    db: Database,
    mia: i64,
    noah: i64,
    source: SourceTarget,
    /// Artist and album in the catalog.
    artist: i64,
    album: i64,
    day_harbour: i64,
}

async fn member(db: &Database, name: &str) -> i64 {
    db.create_member(
        &NewMember {
            username: name,
            email: &format!("{name}@example.com"),
            display_name: name,
            password_hash: None,
        },
        &[] as &[Entitlement],
        t0(),
    )
    .await
    .unwrap()
}

async fn fixture() -> Fixture {
    let db = Database::open_in_memory().await.unwrap();
    let mia = member(&db, "mia").await;
    let noah = member(&db, "noah").await;
    let service = db
        .create_service(
            &NewServiceInstance {
                adapter_type: "lidarr",
                name: "lidarr",
                base_url: "http://x",
                public_url: None,
                credential: &StoredCredential {
                    ciphertext: b"c".to_vec(),
                    recipient: "age1x".to_owned(),
                    class: SecretClass::ServiceCredential,
                },
            },
            t0(),
        )
        .await
        .unwrap()
        .id;
    let mut ids = Vec::new();
    for (kind, title, scheme, value) in [
        ("artist", "The Placeholders", "mb_artist", ARTIST),
        ("album", "Night Harbour", "mb_release_group", ALBUM),
        ("album", "Day Harbour", "mb_release_group", OTHER),
    ] {
        let (id,): (i64,) = sqlx::query_as(
            "INSERT INTO catalog_item (kind, parent_id, title, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?4) RETURNING id",
        )
        .bind(kind)
        .bind(ids.first())
        .bind(title)
        .bind(ts(t0()))
        .fetch_one(db.pool())
        .await
        .unwrap();
        sqlx::query("INSERT INTO catalog_key (catalog_item_id, scheme, value) VALUES (?, ?, ?)")
            .bind(id)
            .bind(scheme)
            .bind(text(value))
            .execute(db.pool())
            .await
            .unwrap();
        ids.push(id);
    }
    Fixture {
        db,
        mia,
        noah,
        source: SourceTarget {
            category: Category::Music,
            service_instance_id: service,
            quality_profile_id: 1,
            root_folder_path: "/music".into(),
            minimum_availability: None,
            metadata_profile_id: Some(1),
        },
        artist: ids[0],
        album: ids[1],
        day_harbour: ids[2],
    }
}

fn typed(title: &str) -> Typed {
    Typed::check(title, None, None, None, None).unwrap()
}

fn album(id: Uuid, found_by: FoundBy) -> Candidate {
    Candidate {
        release_group: id,
        found_by,
        title: "Night Harbour".to_owned(),
        artist_name: "The Placeholders".to_owned(),
        release_type: Some(ReleaseType::Ep),
        released: Released::parse("2026-11"),
        refused: false,
    }
}

impl Fixture {
    async fn note(&self, member: i64, facts: &Facts) -> Noting {
        self.db
            .note_album(member, (ARTIST, "The Placeholders"), facts, t0())
            .await
            .unwrap()
    }

    async fn typed(&self, member: i64, title: &str) -> i64 {
        match self.note(member, &Facts::Typed(typed(title))).await {
            Noting::Noted(id) => id,
            other => panic!("not noted: {other:?}"),
        }
    }

    async fn request(&self, member: i64, note_id: i64, now: DateTime<Utc>) -> Result<i64, DbError> {
        self.db
            .create_request(
                &NewRequest {
                    member_id: member,
                    catalog_item_id: self.artist,
                    follow: RequestFollow::Noted { note_id },
                    units: &[Unit {
                        catalog_item_id: self.album,
                        season_number: None,
                    }],
                    mode: RequestMode::Auto,
                    source: &self.source,
                },
                JOB,
                now,
            )
            .await
            .map(|created| created.request_id)
    }

    async fn missed(&self, member: i64) -> Vec<(i64, MissState)> {
        let missed = self.db.missed_albums(member).await.unwrap();
        missed.iter().map(|(n, m)| (n.id, m.state)).collect()
    }

    async fn read(&self, id: i64) -> Note {
        self.db.album_note(id).await.unwrap().unwrap()
    }

    async fn count(&self, sql: &'static str) -> i64 {
        let (n,): (i64,) = sqlx::query_as(sql).fetch_one(self.db.pool()).await.unwrap();
        n
    }
}

#[tokio::test]
async fn a_member_misses_an_album_once_and_ten_at_most() {
    let f = fixture().await;
    let Noting::Noted(first) = f.note(f.mia, &Facts::Deezer(7)).await else {
        panic!("not noted");
    };
    assert_eq!(f.note(f.mia, &Facts::Deezer(7)).await, Noting::Already);
    assert_eq!(
        f.db.join_album_note(first, f.mia, t0()).await.unwrap(),
        Noting::Already
    );
    for n in 1..10 {
        f.typed(f.mia, &format!("Harbour {n}")).await;
    }
    assert_eq!(
        f.note(f.mia, &Facts::Typed(typed("One too many"))).await,
        Noting::TooMany
    );
    let theirs = f.typed(f.noah, "Elsewhere").await;
    assert_eq!(
        f.db.join_album_note(theirs, f.mia, t0()).await.unwrap(),
        Noting::TooMany
    );
    // A Deezer note holds the ID and nothing it could have read there.
    let note = f.db.album_note(first).await.unwrap().unwrap();
    assert_eq!((note.deezer_id, note.title), (Some(7), None));
}

#[tokio::test]
async fn a_note_ends_with_the_last_who_misses_it() {
    let f = fixture().await;
    let id = f.typed(f.mia, "Night Harbour").await;
    f.db.join_album_note(id, f.noah, t0()).await.unwrap();
    assert!(f.db.withdraw_album_note(id, f.mia, t0()).await.unwrap());
    assert!(!f.db.withdraw_album_note(id, f.mia, t0()).await.unwrap());
    assert_eq!(f.db.open_album_notes_of(ARTIST).await.unwrap().len(), 1);
    assert!(f.db.withdraw_album_note(id, f.noah, t0()).await.unwrap());
    assert_eq!(f.db.open_album_notes_of(ARTIST).await.unwrap(), []);
    assert!(!f.db.has_due_album_notes(t0()).await.unwrap());
    assert_eq!(
        f.db.join_album_note(id, f.mia, t0()).await.unwrap(),
        Noting::Gone
    );
}

/// The request and the end of the note are one transaction: whatever is
/// interrupted, neither happens twice or alone.
#[tokio::test]
async fn a_found_album_becomes_one_request_per_member() {
    let f = fixture().await;
    let id = f.typed(f.mia, "Night Harbour").await;
    f.db.join_album_note(id, f.noah, t0()).await.unwrap();
    // Not found yet: no request.
    assert!(matches!(
        f.request(f.mia, id, t0()).await,
        Err(DbError::NoteEnded)
    ));
    let found = album(ALBUM, FoundBy::Barcode);
    assert!(f.db.album_note_found(id, &found, t0()).await.unwrap());
    assert!(!f.db.album_note_found(id, &found, t0()).await.unwrap());
    let request = f.request(f.mia, id, t0()).await.unwrap();
    assert!(matches!(
        f.request(f.mia, id, t0()).await,
        Err(DbError::RequestOpen | DbError::NoteEnded)
    ));
    assert_eq!(f.count("SELECT COUNT(*) FROM request").await, 1);
    let waiting = f.db.waiting_for_album(id).await.unwrap();
    assert_eq!(
        waiting.iter().map(|m| m.member_id).collect::<Vec<_>>(),
        [f.noah]
    );
    assert_eq!(f.missed(f.mia).await, []);
    // Theirs and only theirs.
    assert!(!f.db.withdraw_album_note(id, f.mia, t0()).await.unwrap());
    // Withdrawn meanwhile: nothing is requested, and nothing is left over.
    f.db.withdraw_album_note(id, f.noah, t0()).await.unwrap();
    assert!(matches!(
        f.request(f.noah, id, t0()).await,
        Err(DbError::NoteEnded)
    ));
    assert_eq!(f.count("SELECT COUNT(*) FROM request").await, 1);
    let event = f.db.request_events(request).await.unwrap().remove(0);
    assert_eq!(
        event.detail.as_deref(),
        Some(crate::requests::FOUND_BY_NOTE)
    );
    // It is no follow's request.
    assert_eq!(
        f.count("SELECT COUNT(*) FROM request WHERE follow != 0")
            .await,
        0
    );
}

#[tokio::test]
async fn a_full_quota_holds_the_note_back_not_a_request() {
    let mut f = fixture().await;
    f.db.set_category_quota(Category::Music, Quota::new(1, 7))
        .await
        .unwrap();
    let mut notes = Vec::new();
    for title in ["Night Harbour", "Day Harbour"] {
        let id = f.typed(f.mia, title).await;
        f.db.album_note_found(id, &album(ALBUM, FoundBy::Admin), t0())
            .await
            .unwrap();
        notes.push(id);
    }
    f.request(f.mia, notes[0], t0()).await.unwrap();
    f.album = f.day_harbour;
    assert!(matches!(
        f.request(f.mia, notes[1], t0()).await,
        Err(DbError::QuotaUsed)
    ));
    assert_eq!(f.count("SELECT COUNT(*) FROM request").await, 1);
    f.db.missed_album_over_quota(notes[1], f.mia, true)
        .await
        .unwrap();
    assert!(f.db.missed_albums(f.mia).await.unwrap()[0].1.over_quota);
    // Room again a week later.
    let later = t0() + TimeDelta::days(8);
    f.request(f.mia, notes[1], later).await.unwrap();
}

#[tokio::test]
async fn a_refused_album_does_not_come_back() {
    let f = fixture().await;
    let id = f.typed(f.mia, "Night Harbour").await;
    let suggestions = [album(ALBUM, FoundBy::Title), album(OTHER, FoundBy::Title)];
    f.db.suggest_albums(&f.read(id).await, &suggestions, t0())
        .await
        .unwrap();
    assert_eq!(f.db.suggested_album_notes().await.unwrap().len(), 1);
    assert!(f.db.refuse_album(id, ALBUM, t0()).await.unwrap());
    assert!(!f.db.refuse_album(id, ALBUM, t0()).await.unwrap());
    assert!(f.db.refuse_album(id, OTHER, t0()).await.unwrap());
    f.db.suggest_albums(&f.read(id).await, &suggestions, t0())
        .await
        .unwrap();
    assert_eq!(f.db.suggested_album_notes().await.unwrap(), []);
    // Nor after a correction, which drops only what was open.
    f.db.correct_album_note(id, &typed("Harbour at Night"), t0())
        .await
        .unwrap();
    f.db.suggest_albums(&f.read(id).await, &suggestions, t0())
        .await
        .unwrap();
    assert_eq!(f.db.suggested_album_notes().await.unwrap(), []);
}

#[tokio::test]
async fn joined_notes_keep_everyone_and_what_was_refused() {
    let f = fixture().await;
    let into = f.typed(f.mia, "Night Harbour").await;
    let Noting::Noted(from) = f.note(f.noah, &Facts::Deezer(7)).await else {
        panic!("not noted");
    };
    f.db.join_album_note(from, f.mia, t0()).await.unwrap();
    f.db.suggest_albums(&f.read(from).await, &[album(OTHER, FoundBy::Title)], t0())
        .await
        .unwrap();
    f.db.refuse_album(from, OTHER, t0()).await.unwrap();
    assert!(!f.db.merge_album_notes(into, into, t0()).await.unwrap());
    assert!(f.db.merge_album_notes(from, into, t0()).await.unwrap());
    assert!(!f.db.merge_album_notes(from, into, t0()).await.unwrap());
    let notes = f.db.album_notes().await.unwrap();
    assert_eq!(notes.len(), 1);
    assert_eq!(notes[0].note.deezer_id, Some(7));
    assert_eq!(notes[0].note.title.as_deref(), Some("Night Harbour"));
    assert_eq!(notes[0].members.len(), 2);
    assert!(notes[0].candidates[0].refused);
    // Another artist's note is never the same album.
    let other =
        f.db.note_album(
            f.mia,
            (OTHER, "Someone Else"),
            &Facts::Typed(typed("Night Harbour")),
            t0(),
        )
        .await
        .unwrap();
    let Noting::Noted(other) = other else {
        panic!("not noted");
    };
    assert!(!f.db.merge_album_notes(other, into, t0()).await.unwrap());
}

#[tokio::test]
async fn closed_and_wrongly_found_notes_can_be_reopened() {
    let f = fixture().await;
    let id = f.typed(f.mia, "Night Harbour").await;
    f.db.close_album_note(id, Some("Never released"), t0())
        .await
        .unwrap();
    assert_eq!(f.missed(f.mia).await, [(id, MissState::Closed)]);
    assert_eq!(
        f.db.reopen_album_note(id, t0()).await.unwrap(),
        Reopening::Reopened
    );
    assert_eq!(f.missed(f.mia).await, [(id, MissState::Waiting)]);
    f.db.album_note_found(id, &album(ALBUM, FoundBy::Admin), t0())
        .await
        .unwrap();
    f.request(f.mia, id, t0()).await.unwrap();
    assert_eq!(
        f.db.reopen_album_note(id, t0()).await.unwrap(),
        Reopening::RequestStands
    );
    sqlx::query("UPDATE request_item SET decision = 'revoked'")
        .execute(f.db.pool())
        .await
        .unwrap();
    assert_eq!(
        f.db.reopen_album_note(id, t0()).await.unwrap(),
        Reopening::Reopened
    );
    assert_eq!(f.missed(f.mia).await, [(id, MissState::Waiting)]);
    let candidates = f.db.album_candidates(&[id]).await.unwrap();
    assert!(candidates[&id][0].refused);
}

#[tokio::test]
async fn the_numbers_count_what_became_of_the_notes() {
    let f = fixture().await;
    for days in [10, 60, 200] {
        let id = f.typed(f.mia, &format!("Harbour {days}")).await;
        f.db.album_note_found(
            id,
            &album(ALBUM, FoundBy::Deezer),
            t0() + TimeDelta::days(days),
        )
        .await
        .unwrap();
    }
    let a = f.typed(f.mia, "Still open").await;
    let b = f.typed(f.noah, "Still opne").await;
    f.db.merge_album_notes(b, a, t0()).await.unwrap();
    assert_eq!(
        f.db.album_note_numbers().await.unwrap(),
        NoteNumbers {
            made: 4,
            found: 3,
            found_within_30_days: 1,
            found_within_90_days: 2,
            open: 1,
        }
    );
}

/// What a newer release writes is left out instead of failing the lists.
#[tokio::test]
async fn states_of_a_newer_release_are_left_out() {
    let f = fixture().await;
    let a = f.typed(f.mia, "Night Harbour").await;
    f.typed(f.mia, "Day Harbour").await;
    f.db.suggest_albums(&f.read(a).await, &[album(ALBUM, FoundBy::Title)], t0())
        .await
        .unwrap();
    write_as_newer_release(
        &f.db,
        "UPDATE album_entry_candidate SET found_by = 'sound';
         UPDATE album_entry SET state = 'ordered' WHERE title = 'Day Harbour';
         UPDATE album_entry SET release_type = 'cassette' WHERE title = 'Night Harbour';",
    )
    .await;
    assert_eq!(f.missed(f.mia).await, [(a, MissState::Waiting)]);
    let notes = f.db.album_notes().await.unwrap();
    assert_eq!(notes.len(), 1);
    assert_eq!(notes[0].candidates, []);
}

#[tokio::test]
async fn a_correction_replaces_the_deezer_id() {
    let f = fixture().await;
    let Noting::Noted(id) = f.note(f.mia, &Facts::Deezer(7)).await else {
        panic!("not noted");
    };
    f.db.correct_album_note(id, &typed("Night Harbour"), t0())
        .await
        .unwrap();
    let note = f.read(id).await;
    assert_eq!(note.deezer_id, None);
    assert_eq!(note.title.as_deref(), Some("Night Harbour"));
}

/// Reopened and matched to the same album after all: a revoked request from
/// before does not stand for the new one.
#[tokio::test]
async fn a_reopened_note_forgets_the_requests_from_before() {
    let f = fixture().await;
    let id = f.typed(f.mia, "Night Harbour").await;
    let found = album(ALBUM, FoundBy::Admin);
    f.db.album_note_found(id, &found, t0()).await.unwrap();
    let request = f.request(f.mia, id, t0()).await.unwrap();
    let asked = async |f: &Fixture| f.db.asked_for_album(id, f.mia, f.album).await.unwrap();
    sqlx::query("UPDATE request_item SET decision = 'revoked'")
        .execute(f.db.pool())
        .await
        .unwrap();
    assert_eq!(asked(&f).await, Some(request));
    let later = t0() + chrono::TimeDelta::hours(1);
    f.db.reopen_album_note(id, later).await.unwrap();
    f.db.album_note_found(id, &found, later).await.unwrap();
    assert_eq!(asked(&f).await, None);
}

/// What an admin did while a run was under way wins.
#[tokio::test]
async fn a_run_does_not_undo_what_an_admin_did_meanwhile() {
    let f = fixture().await;
    let id = f.typed(f.mia, "Night Harbour").await;
    let before = f.read(id).await;
    let later = t0() + chrono::TimeDelta::hours(1);
    f.db.correct_album_note(id, &typed("Day Harbour"), later)
        .await
        .unwrap();
    let found = album(ALBUM, FoundBy::Barcode);
    f.db.suggest_albums(&before, std::slice::from_ref(&found), later)
        .await
        .unwrap();
    f.db.album_note_checked(&before, later + chrono::TimeDelta::days(1))
        .await
        .unwrap();
    assert!(
        !f.db
            .album_note_identified(&before, &found, later)
            .await
            .unwrap()
    );
    assert_eq!(f.read(id).await.next_check_at, later);
    assert!(f.db.album_candidates(&[id]).await.unwrap().is_empty());
    // Refused meanwhile.
    let read = f.read(id).await;
    f.db.suggest_albums(&read, std::slice::from_ref(&found), later)
        .await
        .unwrap();
    f.db.refuse_album(id, ALBUM, later).await.unwrap();
    assert!(
        !f.db
            .album_note_identified(&read, &found, later)
            .await
            .unwrap()
    );
}

/// The album vanishes again after one member got their request: the note
/// goes on for the other alone, and ends with them.
#[tokio::test]
async fn a_lost_album_is_looked_for_by_those_who_wait() {
    let f = fixture().await;
    let id = f.typed(f.mia, "Night Harbour").await;
    f.db.join_album_note(id, f.noah, t0()).await.unwrap();
    f.db.album_note_found(id, &album(ALBUM, FoundBy::Barcode), t0())
        .await
        .unwrap();
    f.request(f.mia, id, t0()).await.unwrap();
    f.db.album_note_lost(id, t0(), t0()).await.unwrap();
    assert!(f.db.album_candidates(&[id]).await.unwrap().is_empty());
    assert_eq!(f.missed(f.noah).await, [(id, MissState::Waiting)]);
    f.db.withdraw_album_note(id, f.noah, t0()).await.unwrap();
    assert_eq!(
        f.count("SELECT COUNT(*) FROM album_entry WHERE state = 'withdrawn'")
            .await,
        1
    );
}
