//! Members' mixes: what they chose, what was built for them, and what Starr
//! keeps of it in their accounts on music servers.
//!
//! Three sides write here, each its own columns, so that none undoes what
//! another did: the member (and whoever deletes them) decides whether there
//! is to be a mix; `mixes.build` stores editions; `playlists.write` alone
//! records what is on the server, and only while it holds the target
//! ([`Database::claim_mix_target`]).
//!
//! A [`MixTarget`] is all that knows a playlist, so it goes only when the
//! playlist is gone or not Starr's any more. Errors and logs never carry a
//! title, a track or a member.

use std::collections::HashMap;

use chrono::{DateTime, TimeDelta, Utc};
use sqlx::SqliteConnection;
use starr_core::plays::Song;

use crate::plays::SOURCE_SPOTIFY;
use crate::{Database, DbError, parse_ts, ts};

/// How long a run may hold a target. One that was interrupted blocks it for
/// that long at most.
pub(crate) const HELD_FOR: TimeDelta = TimeDelta::minutes(10);

/// How long editions are kept that are neither in use nor needed to choose
/// the next one.
const EDITION_RETENTION: TimeDelta = TimeDelta::days(8);

/// [`MixTarget::trouble`] of a playlist that waits because writes to its
/// service are paused.
pub const PAUSED: &str = "paused";

/// [`MixTarget::trouble`] of a playlist whose account the server did not
/// list the last time. It may be gone, or back under a new ID after an
/// update of the server: only an admin can tell.
pub const ACCOUNT_UNLISTED: &str = "account_unlisted";

/// [`MixTarget::trouble`] of a playlist that is not where Starr left it,
/// while it is unknown whether its account still has the ID Starr knows.
/// The next listing of the accounts decides.
pub const ACCOUNT_UNCLEAR: &str = "account_unclear";

/// A member's choice to have mixes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MixSetting {
    /// IANA name.
    pub time_zone: String,
    pub since: DateTime<Utc>,
    /// When their mixes are to be looked at next, as stored: what
    /// [`Database::build_mixes_after`] compares with.
    pub build_after: String,
}

/// What [`Database::turn_mixes_on`] did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TurnedOn {
    Now,
    /// They were on; the time zone is another one.
    OtherTimeZone,
    Unchanged,
}

/// A mix as stored.
#[derive(Clone, PartialEq, Eq)]
pub struct StoredEdition {
    pub id: i64,
    pub built_at: DateTime<Utc>,
    pub seed: u64,
    /// JSON.
    pub about: String,
    /// JSON.
    pub tracks: String,
    /// The edition it took the place of before its time, because of what
    /// the member said about an artist ([`crate::mix_statements`]).
    pub replaces: Option<i64>,
    /// It is that edition without some of its tracks, not another mix.
    pub shortened: bool,
}

/// `id, built_at, seed, about, tracks, replaces, shortened`.
type EditionRow = (i64, String, i64, String, String, Option<i64>, bool);

impl StoredEdition {
    fn from_row(row: EditionRow) -> Result<Self, DbError> {
        let (id, built_at, seed, about, tracks, replaces, shortened) = row;
        Ok(Self {
            id,
            built_at: parse_ts(&built_at)?,
            // The same 64 bits: SQLite knows no unsigned ones.
            seed: seed.cast_unsigned(),
            about,
            tracks,
            replaces,
            shortened,
        })
    }
}

/// A mix to store.
#[derive(Clone, Copy)]
pub struct NewEdition<'a> {
    pub seed: i64,
    pub engine_version: u32,
    /// JSON.
    pub about: &'a str,
    /// JSON.
    pub tracks: &'a str,
    /// The next mixes of this family are chosen by what all earlier ones
    /// were about: none of them is deleted.
    pub keep_earlier: bool,
}

/// What became of a mix that was due.
#[derive(Clone, Copy)]
pub enum Built<'a> {
    Edition(NewEdition<'a>),
    /// Another mix before its time, in place of the edition `replaces`.
    Instead {
        replaces: i64,
        edition: NewEdition<'a>,
    },
    /// The edition `replaces` without some of its tracks. All that tells
    /// when it is renewed and how it looks stays.
    Shortened {
        replaces: i64,
        /// JSON.
        about: &'a str,
        /// JSON.
        tracks: &'a str,
    },
    /// This edition again. Those made of it or after it go, but for one that
    /// is in the member's app.
    Restored(i64),
    /// There is to be none, because of this (JSON).
    Withdrawn(&'a str),
    /// As [`Self::Withdrawn`], before its time: what the member said about an
    /// artist left nothing of this edition.
    Emptied {
        edition: i64,
        /// JSON.
        shortage: &'a str,
    },
}

/// The editions of a mix for one service, and where one account stands.
#[derive(Debug)]
pub struct MixEditions {
    /// The oldest first.
    pub editions: Vec<StoredEdition>,
    /// The one the account has or gets.
    pub current: Option<i64>,
    /// Without a current one: the one it had when what the member said about
    /// an artist left nothing of it.
    pub emptied: Option<i64>,
}

/// An account of a member a mix goes to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MixAccount {
    pub service_id: i64,
    pub owner_id: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TargetState {
    Kept,
    /// The member changed the playlist; it is theirs.
    LetGo,
    /// The member deleted the playlist.
    Deleted,
}

impl TargetState {
    const fn as_str(self) -> &'static str {
        match self {
            Self::Kept => "kept",
            Self::LetGo => "let_go",
            Self::Deleted => "deleted",
        }
    }

    /// One a newer release added is nothing to write to.
    fn parse(state: &str) -> Self {
        match state {
            "kept" => Self::Kept,
            "deleted" => Self::Deleted,
            _ => Self::LetGo,
        }
    }
}

/// What is (or was to be) in a playlist.
#[derive(Clone, PartialEq, Eq)]
pub struct Content {
    pub name: String,
    /// `track.id`s, in order.
    pub tracks: Vec<i64>,
}

/// What Starr knows of the cover of a playlist it keeps.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TargetCover {
    /// A fingerprint of the picture it last set and the playlist it is on.
    pub set: Option<String>,
    /// Failed attempts in a row.
    pub failures: u32,
    /// No attempt before then.
    pub not_before: Option<DateTime<Utc>>,
}

/// One mix in one account, with the playlist there.
#[derive(Clone, PartialEq, Eq)]
pub struct MixTarget {
    pub id: i64,
    /// `None` once the member is deleted.
    pub member_id: Option<i64>,
    pub family: String,
    pub service_id: i64,
    pub owner_id: String,
    /// What is to be there; `None`: no playlist.
    pub edition_id: Option<i64>,
    pub released: bool,

    // Written by `playlists.write` alone.
    pub playlist_id: Option<String>,
    pub written_edition_id: Option<i64>,
    pub written: Option<Content>,
    pub pending: Option<Content>,
    pub namesakes: Vec<String>,
    pub differs_since: Option<DateTime<Utc>>,
    pub trouble: Option<String>,
    pub cover: TargetCover,

    check_after: Option<String>,
    /// Proves that this run holds it.
    busy_until: String,
}

/// A mix in an account, as the member sees it.
#[derive(Clone, PartialEq, Eq)]
pub struct MixView {
    pub family: String,
    pub service_id: i64,
    pub owner_id: String,
    pub state: TargetState,
    /// It is on the server, as far as Starr knows.
    pub in_app: bool,
    /// There is to be a playlist.
    pub wanted: bool,
    /// The edition in the app, or else the one on its way there.
    pub edition: Option<StoredEdition>,
    /// Another edition is to take the place of the one in the app.
    pub newer: bool,
    /// So many tracks, as far as Starr knows.
    pub written_tracks: Option<u32>,
    /// The title it last had there.
    pub written_name: Option<String>,
    /// JSON.
    pub shortage: Option<String>,
    /// Error code of the last attempt; `None` if it went well.
    pub trouble: Option<String>,
}

/// `Debug` without titles and tracks: what a member listens to stays out of
/// logs.
macro_rules! nameless_debug {
    ($($type:ident),+) => {$(
        impl std::fmt::Debug for $type {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str(concat!(stringify!($type), "(..)"))
            }
        }
    )+};
}
nameless_debug!(StoredEdition, Content, MixTarget, MixView);

/// Whose a target is, for deciding whether Starr may write there.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TargetOwner {
    /// Neither suspended nor being deleted.
    pub active: bool,
    /// The member is gone for good.
    pub ended: bool,
    pub account: AccountOwner,
}

/// Whose account it is that a target's playlist is in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AccountOwner {
    /// The target's member.
    Theirs,
    /// Another member.
    SomebodyElses,
    /// No member that Starr knows of.
    Nobodys,
    /// The target's member's, but the server did not list it the last time.
    Unlisted,
}

/// A track as a playlist refers to it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlaylistTrack {
    pub id: i64,
    pub remote_id: String,
    /// The last listing had it.
    pub present: bool,
}

/// A track for the engine.
#[derive(Clone)]
pub struct MixTrack {
    /// Its row.
    pub id: i64,
    pub song: Song,
    /// As the server tags it; often none.
    pub genres: Vec<String>,
}
nameless_debug!(MixTrack);

/// One play of a track for the engine.
#[derive(Clone, Copy)]
pub struct TrackPlay {
    /// Unix seconds.
    pub at: i64,
    pub track: i64,
    /// Only from a streaming history.
    pub streamed_ms: Option<u32>,
}
nameless_debug!(TrackPlay);

impl std::fmt::Debug for NewEdition<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("NewEdition(..)")
    }
}

impl std::fmt::Debug for Built<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Edition(_) => "Edition(..)",
            Self::Instead { .. } => "Instead(..)",
            Self::Shortened { .. } => "Shortened(..)",
            Self::Restored(_) => "Restored(..)",
            Self::Withdrawn(_) => "Withdrawn(..)",
            Self::Emptied { .. } => "Emptied(..)",
        })
    }
}

macro_rules! target_columns {
    () => {
        "id, member_id, family, service_instance_id, owner_id, edition_id,
         released_at IS NOT NULL AS released, playlist_id, written_edition_id, written_name,
         written, pending_name, pending, namesakes, differs_since, trouble, cover,
         cover_failures, cover_after, check_after, busy_until"
    };
}

/// Whether a target is to be looked at now (`?1`): its time has come, or it
/// waited for a pause that is over, however that ended.
macro_rules! due {
    () => {
        "(busy_until IS NULL OR busy_until <= ?1)
         AND (check_after <= ?1 OR (trouble = 'paused' AND EXISTS (
             SELECT 1 FROM service_instance s
             WHERE s.id = mix_target.service_instance_id AND s.writes_paused_at IS NULL)))"
    };
}

/// The target looked at longest ago that is due, on none of some services.
/// It no longer waits for the end of a pause then, nor for the time set with
/// it: an interrupted run leaves it due.
const CLAIM: &str = concat!(
    "UPDATE mix_target SET busy_until = ?2, trouble = nullif(trouble, 'paused'),
         check_after = min(check_after, ?1) WHERE id = (
         SELECT id FROM mix_target
         WHERE ",
    due!(),
    " AND service_instance_id NOT IN (SELECT value FROM json_each(?3))
         ORDER BY check_after, id LIMIT 1)
     RETURNING ",
    target_columns!()
);

/// What was decided about the target meanwhile wins over the next time. The
/// edition may have been deleted since the target was claimed.
const SAVE: &str = "UPDATE mix_target SET playlist_id = ?3,
         written_edition_id = (SELECT id FROM mix_edition WHERE id = ?4),
         written_name = ?5, written = ?6, pending_name = ?7, pending = ?8, namesakes = ?9,
         differs_since = ?10, trouble = ?11, cover = ?15, cover_failures = ?16,
         cover_after = ?17,
         busy_until = iif(?12, NULL, busy_until),
         check_after = iif(?12 AND check_after IS ?13, ?14, check_after)
     WHERE id = ?1 AND busy_until = ?2";

/// A member's plays of tracks a service has, in no order.
const TRACK_PLAYS: &str = "SELECT p.played_at, m.track_id,
         iif(p.source = ?3, coalesce(p.ms_heard, 0), NULL)
     FROM play p CROSS JOIN song_track m
         ON m.service_instance_id = ?2 AND m.song_id = p.song_id
     WHERE p.member_id = ?1 AND m.track_id IS NOT NULL";

#[derive(sqlx::FromRow)]
struct TargetRow {
    id: i64,
    member_id: Option<i64>,
    family: String,
    service_instance_id: i64,
    owner_id: String,
    edition_id: Option<i64>,
    released: bool,
    playlist_id: Option<String>,
    written_edition_id: Option<i64>,
    written_name: Option<String>,
    written: Option<String>,
    pending_name: Option<String>,
    pending: Option<String>,
    namesakes: Option<String>,
    differs_since: Option<String>,
    trouble: Option<String>,
    cover: Option<String>,
    cover_failures: u32,
    cover_after: Option<String>,
    check_after: Option<String>,
    busy_until: String,
}

impl TryFrom<TargetRow> for MixTarget {
    type Error = DbError;

    fn try_from(row: TargetRow) -> Result<Self, DbError> {
        let content = |name: Option<String>, tracks: Option<String>| match (name, tracks) {
            (Some(name), Some(tracks)) => Ok::<_, DbError>(Some(Content {
                name,
                tracks: serde_json::from_str(&tracks)?,
            })),
            _ => Ok(None),
        };
        Ok(Self {
            id: row.id,
            member_id: row.member_id,
            family: row.family,
            service_id: row.service_instance_id,
            owner_id: row.owner_id,
            edition_id: row.edition_id,
            released: row.released,
            playlist_id: row.playlist_id,
            written_edition_id: row.written_edition_id,
            written: content(row.written_name, row.written)?,
            pending: content(row.pending_name, row.pending)?,
            namesakes: match row.namesakes {
                Some(ids) => serde_json::from_str(&ids)?,
                None => Vec::new(),
            },
            differs_since: row.differs_since.as_deref().map(parse_ts).transpose()?,
            trouble: row.trouble,
            cover: TargetCover {
                set: row.cover,
                failures: row.cover_failures,
                not_before: row.cover_after.as_deref().map(parse_ts).transpose()?,
            },
            check_after: row.check_after,
            busy_until: row.busy_until,
        })
    }
}

/// Targets of the member that Starr no longer keeps: those whose playlist is
/// the member's are forgotten, as are those without one; the playlists of
/// the others are to be removed. `family`: only this one.
async fn let_targets_end(
    conn: &mut SqliteConnection,
    member_id: i64,
    family: Option<&str>,
    now: DateTime<Utc>,
) -> Result<(), DbError> {
    // One a run is at may be getting its playlist right now.
    sqlx::query(
        "DELETE FROM mix_target WHERE member_id = ?1 AND (?2 IS NULL OR family = ?2)
             AND (state <> 'kept'
                  OR (playlist_id IS NULL AND pending IS NULL AND busy_until IS NULL))",
    )
    .bind(member_id)
    .bind(family)
    .execute(&mut *conn)
    .await?;
    sqlx::query(
        "UPDATE mix_target SET edition_id = NULL, withdrawn_edition_id = NULL, shortage = NULL,
             check_after = ?3
         WHERE member_id = ?1 AND (?2 IS NULL OR family = ?2)",
    )
    .bind(member_id)
    .bind(family)
    .bind(ts(now))
    .execute(conn)
    .await?;
    Ok(())
}

/// Start afresh where the member changed or deleted a playlist.
async fn forget_ended(
    conn: &mut SqliteConnection,
    member_id: i64,
    family: Option<&str>,
) -> Result<(), DbError> {
    sqlx::query(
        "DELETE FROM mix_target
         WHERE member_id = ?1 AND (?2 IS NULL OR family = ?2) AND state <> 'kept'",
    )
    .bind(member_id)
    .bind(family)
    .execute(conn)
    .await?;
    Ok(())
}

async fn turn_off(
    conn: &mut SqliteConnection,
    member_id: i64,
    now: DateTime<Utc>,
) -> Result<bool, DbError> {
    let was_on = sqlx::query("DELETE FROM mix_setting WHERE member_id = ?")
        .bind(member_id)
        .execute(&mut *conn)
        .await?
        .rows_affected()
        == 1;
    let_targets_end(conn, member_id, None, now).await?;
    Ok(was_on)
}

/// An admin gave the member another account on a service, or none: hands off
/// the playlists in the `left` one. Those in the account that `came` (back)
/// are the member's again.
///
/// If the server no longer lists the one that left, it may be the account
/// that came, under a new ID after an update of the server. Its playlists
/// then go along and are looked for there by their names: found, they go on;
/// not found, they are made anew. None is taken for deleted by the member.
pub(crate) async fn account_changed(
    conn: &mut SqliteConnection,
    member_id: i64,
    service_id: i64,
    left: Option<&str>,
    came: Option<&str>,
    now: DateTime<Utc>,
) -> Result<(), DbError> {
    if let (Some(left), Some(came)) = (left, came)
        && !crate::remote_accounts::is_listed(conn, service_id, left).await?
    {
        // Where the account that came has a target of the same mix already,
        // that one stays and this one is released below. A run at one of
        // them finds it taken over and writes nothing more.
        sqlx::query(
            "UPDATE OR IGNORE mix_target SET owner_id = ?4, playlist_id = NULL,
                 differs_since = NULL, trouble = NULL, check_after = ?5, busy_until = NULL
             WHERE member_id = ?1 AND service_instance_id = ?2 AND owner_id = ?3
                 AND state = 'kept' AND released_at IS NULL",
        )
        .bind(member_id)
        .bind(service_id)
        .bind(left)
        .bind(came)
        .bind(ts(now))
        .execute(&mut *conn)
        .await?;
    }
    sqlx::query(
        "UPDATE mix_target SET released_at = iif(owner_id = ?3, ?5, NULL),
             check_after = iif(owner_id = ?3, NULL, ?5)
         WHERE member_id = ?1 AND service_instance_id = ?2 AND owner_id IN (?3, ?4)
             AND state = 'kept'",
    )
    .bind(member_id)
    .bind(service_id)
    .bind(left)
    .bind(came)
    .bind(ts(now))
    .execute(&mut *conn)
    .await?;
    crate::kept_mixes::account_changed(conn, member_id, service_id, left, came, now).await?;
    sqlx::query("UPDATE mix_setting SET build_after = ? WHERE member_id = ?")
        .bind(ts(now))
        .bind(member_id)
        .execute(conn)
        .await?;
    Ok(())
}

/// Add an edition of a mix; its row.
async fn add_edition(
    conn: &mut SqliteConnection,
    mix: i64,
    service_id: i64,
    edition: NewEdition<'_>,
    replaces: Option<i64>,
    now: DateTime<Utc>,
) -> Result<i64, DbError> {
    let (id,): (i64,) = sqlx::query_as(
        "INSERT INTO mix_edition (mix_id, service_instance_id, built_at, seed, engine_version,
             about, tracks, replaces)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?) RETURNING id",
    )
    .bind(mix)
    .bind(service_id)
    .bind(ts(now))
    .bind(edition.seed)
    .bind(edition.engine_version)
    .bind(edition.about)
    .bind(edition.tracks)
    .bind(replaces)
    .fetch_one(conn)
    .await?;
    Ok(id)
}

/// The edition is what is to be in the target's playlist.
async fn show_edition(
    conn: &mut SqliteConnection,
    target: i64,
    edition: i64,
    now: DateTime<Utc>,
) -> Result<(), DbError> {
    sqlx::query(
        "UPDATE mix_target SET edition_id = ?, withdrawn_edition_id = NULL, shortage = NULL,
             check_after = ?
         WHERE id = ?",
    )
    .bind(edition)
    .bind(ts(now))
    .bind(target)
    .execute(conn)
    .await?;
    Ok(())
}

/// There is to be no playlist, because of this (JSON), and which edition was
/// emptied by what the member said, if it was that.
async fn show_none(
    conn: &mut SqliteConnection,
    target: i64,
    shortage: &str,
    emptied: Option<i64>,
    now: DateTime<Utc>,
) -> Result<(), DbError> {
    sqlx::query(
        "UPDATE mix_target SET edition_id = NULL, shortage = ?2, withdrawn_edition_id = ?3,
             check_after = iif(playlist_id IS NULL AND pending IS NULL
                 AND busy_until IS NULL, NULL, ?4)
         WHERE id = ?1",
    )
    .bind(target)
    .bind(shortage)
    .bind(emptied)
    .bind(ts(now))
    .execute(conn)
    .await?;
    Ok(())
}

/// Store an edition of the mix without some of its tracks; `None` if there is
/// no such edition.
async fn shorten_edition(
    conn: &mut SqliteConnection,
    mix: i64,
    edition: i64,
    about: &str,
    tracks: &str,
) -> Result<Option<i64>, DbError> {
    let id: Option<(i64,)> = sqlx::query_as(
        "INSERT INTO mix_edition (mix_id, service_instance_id, built_at, seed, engine_version,
             about, tracks, replaces, shortened)
         SELECT mix_id, service_instance_id, built_at, seed, engine_version, ?2, ?3, id, 1
         FROM mix_edition WHERE id = ?1 AND mix_id = ?4 RETURNING id",
    )
    .bind(edition)
    .bind(about)
    .bind(tracks)
    .bind(mix)
    .fetch_optional(conn)
    .await?;
    Ok(id.map(|(id,)| id))
}

/// Delete what was made in an edition's place, all that came after it, but
/// for those in use.
async fn forget_replacements(
    conn: &mut SqliteConnection,
    mix: i64,
    service_id: i64,
    edition: i64,
) -> Result<(), DbError> {
    sqlx::query(
        "DELETE FROM mix_edition AS e
         WHERE mix_id = ? AND service_instance_id = ? AND id > ?
             AND NOT EXISTS (SELECT 1 FROM mix_target t WHERE t.edition_id = e.id)
             AND NOT EXISTS (SELECT 1 FROM mix_target t WHERE t.written_edition_id = e.id)",
    )
    .bind(mix)
    .bind(service_id)
    .bind(edition)
    .execute(conn)
    .await?;
    Ok(())
}

/// Delete a mix's editions built before a time, but for those in use.
async fn forget_editions(
    conn: &mut SqliteConnection,
    mix: i64,
    before: DateTime<Utc>,
) -> Result<(), DbError> {
    sqlx::query(
        "DELETE FROM mix_edition AS e WHERE mix_id = ? AND built_at < ?
             AND NOT EXISTS (SELECT 1 FROM mix_target t WHERE t.edition_id = e.id)
             AND NOT EXISTS (SELECT 1 FROM mix_target t WHERE t.written_edition_id = e.id)",
    )
    .bind(mix)
    .bind(ts(before))
    .execute(conn)
    .await?;
    Ok(())
}

impl Database {
    /// Turn mixes on for a member, with those of `families` they had last,
    /// or all if that is none; or note the time zone if they are on.
    pub async fn turn_mixes_on(
        &self,
        member_id: i64,
        time_zone: &str,
        families: &[&str],
        now: DateTime<Utc>,
    ) -> Result<TurnedOn, DbError> {
        let mut tx = self.begin_write().await?;
        let before: Option<(String,)> =
            sqlx::query_as("SELECT time_zone FROM mix_setting WHERE member_id = ?")
                .bind(member_id)
                .fetch_optional(&mut *tx)
                .await?;
        let done = match before {
            Some((zone,)) if zone == time_zone => return Ok(TurnedOn::Unchanged),
            Some(_) => TurnedOn::OtherTimeZone,
            None => TurnedOn::Now,
        };
        sqlx::query(
            "INSERT INTO mix_setting (member_id, time_zone, since, build_after)
             VALUES (?1, ?2, ?3, ?3)
             ON CONFLICT (member_id) DO UPDATE SET
                 time_zone = excluded.time_zone, build_after = excluded.build_after",
        )
        .bind(member_id)
        .bind(time_zone)
        .bind(ts(now))
        .execute(&mut *tx)
        .await?;
        if done == TurnedOn::Now {
            // Before the new ones, or those would count as what they had.
            sqlx::query(
                "UPDATE mix SET enabled = 1 WHERE member_id = ?1 AND NOT EXISTS
                     (SELECT 1 FROM mix WHERE member_id = ?1 AND enabled = 1)",
            )
            .bind(member_id)
            .execute(&mut *tx)
            .await?;
            for family in families {
                sqlx::query(
                    "INSERT INTO mix (member_id, family, enabled) VALUES (?, ?, 1)
                     ON CONFLICT (member_id, family) DO NOTHING",
                )
                .bind(member_id)
                .bind(family)
                .execute(&mut *tx)
                .await?;
            }
            forget_ended(&mut tx, member_id, None).await?;
        }
        tx.commit().await?;
        Ok(done)
    }

    /// Note another time zone, if the member has mixes on. False if they are
    /// off or the zone is the same.
    pub async fn set_mix_time_zone(
        &self,
        member_id: i64,
        time_zone: &str,
        now: DateTime<Utc>,
    ) -> Result<bool, DbError> {
        let changed = sqlx::query(
            "UPDATE mix_setting SET time_zone = ?2, build_after = ?3
             WHERE member_id = ?1 AND time_zone <> ?2",
        )
        .bind(member_id)
        .bind(time_zone)
        .bind(ts(now))
        .execute(&self.pool)
        .await?;
        Ok(changed.rows_affected() == 1)
    }

    /// Turn a member's mixes off; their playlists are removed by
    /// `playlists.write`. False if they were off.
    pub async fn turn_mixes_off(
        &self,
        member_id: i64,
        now: DateTime<Utc>,
    ) -> Result<bool, DbError> {
        let mut tx = self.begin_write().await?;
        let was_on = turn_off(&mut tx, member_id, now).await?;
        tx.commit().await?;
        Ok(was_on)
    }

    /// Turn a kind of mix on or off: all of `families`, which are one kind
    /// for the member ("Your mixes" are several). On also starts them again
    /// where the member changed or deleted the playlist. False while mixes
    /// are off.
    pub async fn set_mix_family(
        &self,
        member_id: i64,
        families: &[&str],
        enabled: bool,
        now: DateTime<Utc>,
    ) -> Result<bool, DbError> {
        let mut tx = self.begin_write().await?;
        let on = sqlx::query("UPDATE mix_setting SET build_after = ? WHERE member_id = ?")
            .bind(ts(now))
            .bind(member_id)
            .execute(&mut *tx)
            .await?
            .rows_affected()
            == 1;
        if !on {
            tx.rollback().await?;
            return Ok(false);
        }
        for family in families {
            sqlx::query(
                "INSERT INTO mix (member_id, family, enabled) VALUES (?, ?, ?)
                 ON CONFLICT (member_id, family) DO UPDATE SET enabled = excluded.enabled",
            )
            .bind(member_id)
            .bind(family)
            .bind(enabled)
            .execute(&mut *tx)
            .await?;
            if enabled {
                forget_ended(&mut tx, member_id, Some(family)).await?;
            } else {
                let_targets_end(&mut tx, member_id, Some(family), now).await?;
            }
        }
        tx.commit().await?;
        Ok(true)
    }

    /// The member's plays are deleted: so is all that was made of them. The
    /// playlists are removed by `playlists.write`, but for the editions the
    /// member kept. False if mixes were off.
    pub async fn delete_mixes(&self, member_id: i64, now: DateTime<Utc>) -> Result<bool, DbError> {
        let mut tx = self.begin_write().await?;
        let was_on = turn_off(&mut tx, member_id, now).await?;
        sqlx::query("DELETE FROM mix WHERE member_id = ?")
            .bind(member_id)
            .execute(&mut *tx)
            .await?;
        crate::kept_mixes::forget(&mut tx, member_id).await?;
        tx.commit().await?;
        Ok(was_on)
    }

    /// [`Self::delete_mixes`] for every tombstoned member (an older release
    /// leaves them behind).
    pub(crate) async fn delete_tombstoned_mixes(&self, now: DateTime<Utc>) -> Result<(), DbError> {
        let members: Vec<(i64,)> = sqlx::query_as(
            "SELECT member_id FROM member_deletion d WHERE tombstoned_at IS NOT NULL
                 AND (EXISTS (SELECT 1 FROM mix WHERE mix.member_id = d.member_id)
                      OR EXISTS (SELECT 1 FROM mix_setting s WHERE s.member_id = d.member_id)
                      OR EXISTS (SELECT 1 FROM kept_mix k WHERE k.member_id = d.member_id))",
        )
        .fetch_all(&self.pool)
        .await?;
        for (member_id,) in members {
            self.delete_mixes(member_id, now).await?;
        }
        sqlx::query(
            "DELETE FROM mix_statement WHERE member_id IN
                 (SELECT member_id FROM member_deletion WHERE tombstoned_at IS NOT NULL)",
        )
        .execute(&self.pool)
        .await?;
        // Of members who are gone altogether: nothing of Starr's is there.
        sqlx::query(
            "DELETE FROM mix_target WHERE member_id IS NULL
                 AND (state <> 'kept' OR released_at IS NOT NULL
                      OR (playlist_id IS NULL AND pending IS NULL AND busy_until IS NULL))",
        )
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// `None` while the member has mixes off.
    pub async fn mix_setting(&self, member_id: i64) -> Result<Option<MixSetting>, DbError> {
        let row: Option<(String, String, String)> = sqlx::query_as(
            "SELECT time_zone, since, build_after FROM mix_setting WHERE member_id = ?",
        )
        .bind(member_id)
        .fetch_optional(&self.pool)
        .await?;
        row.map(|(time_zone, since, build_after)| {
            Ok(MixSetting {
                time_zone,
                since: parse_ts(&since)?,
                build_after,
            })
        })
        .transpose()
    }

    /// The families the member has turned on, whether or not mixes are.
    pub async fn mix_families(&self, member_id: i64) -> Result<Vec<String>, DbError> {
        let rows: Vec<(String,)> =
            sqlx::query_as("SELECT family FROM mix WHERE member_id = ? AND enabled = 1")
                .bind(member_id)
                .fetch_all(&self.pool)
                .await?;
        Ok(rows.into_iter().map(|(family,)| family).collect())
    }

    /// The member's mixes in all accounts they have or had.
    pub async fn mix_views(&self, member_id: i64) -> Result<Vec<MixView>, DbError> {
        #[derive(sqlx::FromRow)]
        struct Row {
            family: String,
            service_instance_id: i64,
            owner_id: String,
            state: String,
            in_app: bool,
            wanted: bool,
            newer: bool,
            written_tracks: Option<u32>,
            written_name: Option<String>,
            shortage: Option<String>,
            trouble: Option<String>,
            id: Option<i64>,
            built_at: Option<String>,
            seed: Option<i64>,
            about: Option<String>,
            tracks: Option<String>,
            replaces: Option<i64>,
            shortened: Option<bool>,
        }
        let rows: Vec<Row> = sqlx::query_as(
            "SELECT t.family, t.service_instance_id, t.owner_id, t.state,
                 t.playlist_id IS NOT NULL AND t.written IS NOT NULL AS in_app,
                 t.edition_id IS NOT NULL AS wanted,
                 t.playlist_id IS NOT NULL AND t.written IS NOT NULL AND t.edition_id IS NOT NULL
                     AND t.edition_id IS NOT t.written_edition_id AS newer,
                 json_array_length(t.written) AS written_tracks, t.written_name, t.shortage,
                 t.trouble,
                 e.id, e.built_at, e.seed, e.about, e.tracks, e.replaces, e.shortened
             FROM mix_target t
             LEFT JOIN mix_edition e ON e.id = iif(t.playlist_id IS NULL OR t.written IS NULL,
                 coalesce(t.edition_id, t.written_edition_id), t.written_edition_id)
             WHERE t.member_id = ? AND t.released_at IS NULL
             ORDER BY t.service_instance_id, t.id",
        )
        .bind(member_id)
        .fetch_all(&self.pool)
        .await?;
        rows.into_iter()
            .map(|row| {
                let edition = match (row.id, row.built_at, row.seed, row.about, row.tracks) {
                    (Some(id), Some(built_at), Some(seed), Some(about), Some(tracks)) => {
                        let shortened = row.shortened.unwrap_or_default();
                        let row = (id, built_at, seed, about, tracks, row.replaces, shortened);
                        Some(StoredEdition::from_row(row)?)
                    }
                    _ => None,
                };
                Ok(MixView {
                    family: row.family,
                    service_id: row.service_instance_id,
                    owner_id: row.owner_id,
                    state: TargetState::parse(&row.state),
                    in_app: row.in_app,
                    wanted: row.wanted,
                    edition,
                    newer: row.newer,
                    written_tracks: row.written_tracks,
                    written_name: row.written_name,
                    shortage: row.shortage,
                    trouble: row.trouble,
                })
            })
            .collect()
    }

    /// The accounts the member has on music servers, as far as Starr last
    /// saw them.
    pub async fn mix_accounts(&self, member_id: i64) -> Result<Vec<MixAccount>, DbError> {
        let rows: Vec<(i64, String)> = sqlx::query_as(
            "SELECT a.service_instance_id, a.remote_id FROM service_account a
             LEFT JOIN remote_account r ON r.service_instance_id = a.service_instance_id
                 AND r.remote_id = a.remote_id
             WHERE a.member_id = ? AND a.remote_id IS NOT NULL AND r.gone_since IS NULL
             ORDER BY a.service_instance_id",
        )
        .bind(member_id)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows
            .into_iter()
            .map(|(service_id, owner_id)| MixAccount {
                service_id,
                owner_id,
            })
            .collect())
    }

    // What `mixes.build` needs.

    /// Whether it is time to look for mixes to build.
    pub async fn has_due_mixes(&self, now: DateTime<Utc>) -> Result<bool, DbError> {
        let (found,): (bool,) =
            sqlx::query_as("SELECT EXISTS (SELECT 1 FROM mix_setting WHERE build_after <= ?)")
                .bind(ts(now))
                .fetch_one(&self.pool)
                .await?;
        Ok(found)
    }

    /// The members it is time for.
    pub async fn members_with_due_mixes(&self, now: DateTime<Utc>) -> Result<Vec<i64>, DbError> {
        let rows: Vec<(i64,)> = sqlx::query_as(
            "SELECT member_id FROM mix_setting WHERE build_after <= ? ORDER BY build_after",
        )
        .bind(ts(now))
        .fetch_all(&self.pool)
        .await?;
        Ok(rows.into_iter().map(|(id,)| id).collect())
    }

    /// Look at this member's mixes again at `next`. False, and nothing
    /// changed, if something asked for a look since `seen` was read
    /// ([`MixSetting::build_after`]).
    pub async fn build_mixes_after(
        &self,
        member_id: i64,
        seen: &str,
        next: DateTime<Utc>,
    ) -> Result<bool, DbError> {
        let put_off = sqlx::query(
            "UPDATE mix_setting SET build_after = ? WHERE member_id = ? AND build_after = ?",
        )
        .bind(ts(next))
        .bind(member_id)
        .bind(seen)
        .execute(&self.pool)
        .await?;
        Ok(put_off.rows_affected() > 0)
    }

    /// Songs were matched on a service, or its tracks measured: members who
    /// had too little for one of these mixes may have enough now.
    pub async fn rebuild_short_mixes(
        &self,
        service_id: i64,
        families: &[&str],
        now: DateTime<Utc>,
    ) -> Result<(), DbError> {
        sqlx::query(
            "UPDATE mix_setting SET build_after = ?1 WHERE build_after > ?1 AND member_id IN
                 (SELECT member_id FROM mix_target
                  WHERE service_instance_id = ?2 AND state = 'kept' AND edition_id IS NULL
                      AND family IN (SELECT value FROM json_each(?3)))",
        )
        .bind(ts(now))
        .bind(service_id)
        .bind(serde_json::to_string(families)?)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// The latest edition of a member's mix for one service as it was built,
    /// whether the mix is on or not.
    pub async fn last_mix_edition(
        &self,
        member_id: i64,
        family: &str,
        service_id: i64,
    ) -> Result<Option<StoredEdition>, DbError> {
        let row: Option<EditionRow> = sqlx::query_as(
            "SELECT e.id, e.built_at, e.seed, e.about, e.tracks, e.replaces, e.shortened
             FROM mix_edition e JOIN mix m ON m.id = e.mix_id
             WHERE m.member_id = ? AND m.family = ? AND e.service_instance_id = ?
                 AND e.shortened = 0
             ORDER BY e.id DESC LIMIT 1",
        )
        .bind(member_id)
        .bind(family)
        .bind(service_id)
        .fetch_optional(&self.pool)
        .await?;
        row.map(StoredEdition::from_row).transpose()
    }

    /// The editions of a mix for `account` and its service. `None` if the mix is off, or if the member changed or
    /// deleted its playlist in this account.
    pub async fn mix_editions(
        &self,
        member_id: i64,
        family: &str,
        account: &MixAccount,
    ) -> Result<Option<MixEditions>, DbError> {
        type Row = (i64, Option<i64>, Option<i64>, Option<String>);
        let row: Option<Row> = sqlx::query_as(
            "SELECT m.id, t.edition_id, t.withdrawn_edition_id, t.state FROM mix m
             JOIN mix_setting s ON s.member_id = m.member_id
             LEFT JOIN mix_target t ON t.member_id = m.member_id AND t.family = m.family
                 AND t.service_instance_id = ? AND t.owner_id = ?
             WHERE m.member_id = ? AND m.family = ? AND m.enabled = 1",
        )
        .bind(account.service_id)
        .bind(&account.owner_id)
        .bind(member_id)
        .bind(family)
        .fetch_optional(&self.pool)
        .await?;
        let Some((mix, current, emptied, state)) = row else {
            return Ok(None);
        };
        if state.is_some_and(|state| TargetState::parse(&state) != TargetState::Kept) {
            return Ok(None);
        }
        let rows: Vec<EditionRow> = sqlx::query_as(
            "SELECT id, built_at, seed, about, tracks, replaces, shortened FROM mix_edition
             WHERE mix_id = ? AND service_instance_id = ? ORDER BY id",
        )
        .bind(mix)
        .bind(account.service_id)
        .fetch_all(&self.pool)
        .await?;
        let editions = rows
            .into_iter()
            .map(StoredEdition::from_row)
            .collect::<Result<_, _>>()?;
        Ok(Some(MixEditions {
            editions,
            current,
            emptied: emptied.filter(|_| current.is_none()),
        }))
    }

    /// All tracks a service has.
    pub async fn mix_tracks(&self, service_id: i64) -> Result<Vec<MixTrack>, DbError> {
        const PAGE: u32 = 5_000;
        let mut songs = Vec::new();
        let mut after = 0;
        loop {
            let tracks = self.present_tracks(service_id, after, PAGE).await?;
            let Some(last) = tracks.last() else {
                return Ok(songs);
            };
            after = last.id;
            songs.extend(tracks.into_iter().map(|row| MixTrack {
                id: row.id,
                song: row.track.song,
                genres: row.track.genres,
            }));
        }
    }

    /// The member's plays of tracks a service has.
    pub async fn track_plays(
        &self,
        member_id: i64,
        service_id: i64,
    ) -> Result<Vec<TrackPlay>, DbError> {
        let rows: Vec<(i64, i64, Option<i64>)> = sqlx::query_as(TRACK_PLAYS)
            .bind(member_id)
            .bind(service_id)
            .bind(SOURCE_SPOTIFY)
            .fetch_all(&self.pool)
            .await?;
        Ok(rows
            .into_iter()
            .map(|(at, track, streamed_ms)| TrackPlay {
                at,
                track,
                streamed_ms: streamed_ms.map(|ms| u32::try_from(ms).unwrap_or(u32::MAX)),
            })
            .collect())
    }

    /// Store what became of a mix. False, and nothing stored, if the member
    /// turned it off meanwhile, or changed or deleted the playlist.
    pub async fn store_mix(
        &self,
        member_id: i64,
        family: &str,
        account: &MixAccount,
        built: Built<'_>,
        now: DateTime<Utc>,
    ) -> Result<bool, DbError> {
        let mut tx = self.begin_write().await?;
        let mix: Option<(i64,)> = sqlx::query_as(
            "SELECT m.id FROM mix m JOIN mix_setting s ON s.member_id = m.member_id
             WHERE m.member_id = ? AND m.family = ? AND m.enabled = 1",
        )
        .bind(member_id)
        .bind(family)
        .fetch_optional(&mut *tx)
        .await?;
        let Some((mix,)) = mix else {
            return Ok(false);
        };
        sqlx::query(
            "INSERT INTO mix_target (member_id, family, service_instance_id, owner_id)
             SELECT ?, ?, id, ? FROM service_instance WHERE id = ?
             ON CONFLICT DO NOTHING",
        )
        .bind(member_id)
        .bind(family)
        .bind(&account.owner_id)
        .bind(account.service_id)
        .execute(&mut *tx)
        .await?;
        let target: Option<(i64, String)> = sqlx::query_as(
            "SELECT id, state FROM mix_target WHERE member_id = ? AND family = ?
                 AND service_instance_id = ? AND owner_id = ?",
        )
        .bind(member_id)
        .bind(family)
        .bind(account.service_id)
        .bind(&account.owner_id)
        .fetch_optional(&mut *tx)
        .await?;
        let Some((target, state)) = target else {
            return Ok(false);
        };
        if TargetState::parse(&state) != TargetState::Kept {
            return Ok(false);
        }
        match built {
            Built::Withdrawn(shortage) => show_none(&mut tx, target, shortage, None, now).await?,
            Built::Emptied { edition, shortage } => {
                show_none(&mut tx, target, shortage, Some(edition), now).await?;
            }
            Built::Edition(edition) => {
                let id = add_edition(&mut tx, mix, account.service_id, edition, None, now).await?;
                show_edition(&mut tx, target, id, now).await?;
                if !edition.keep_earlier {
                    forget_editions(&mut tx, mix, now - EDITION_RETENTION).await?;
                }
            }
            Built::Instead { replaces, edition } => {
                let (service, replaces) = (account.service_id, Some(replaces));
                let id = add_edition(&mut tx, mix, service, edition, replaces, now).await?;
                show_edition(&mut tx, target, id, now).await?;
            }
            Built::Shortened {
                replaces,
                about,
                tracks,
            } => {
                let id = shorten_edition(&mut tx, mix, replaces, about, tracks).await?;
                let Some(id) = id else { return Ok(false) };
                show_edition(&mut tx, target, id, now).await?;
            }
            Built::Restored(id) => {
                let known = sqlx::query("SELECT 1 FROM mix_edition WHERE id = ? AND mix_id = ?")
                    .bind(id)
                    .bind(mix)
                    .fetch_optional(&mut *tx)
                    .await?;
                if known.is_none() {
                    return Ok(false);
                }
                show_edition(&mut tx, target, id, now).await?;
                forget_replacements(&mut tx, mix, account.service_id, id).await?;
            }
        }
        tx.commit().await?;
        Ok(true)
    }

    // What `playlists.write` needs.

    /// Whether a playlist is to be written, checked or removed.
    pub async fn has_due_playlists(&self, now: DateTime<Utc>) -> Result<bool, DbError> {
        let (found,): (bool,) = sqlx::query_as(concat!(
            "SELECT EXISTS (SELECT 1 FROM mix_target WHERE ",
            due!(),
            ")"
        ))
        .bind(ts(now))
        .fetch_one(&self.pool)
        .await?;
        Ok(found || self.has_due_kept_mixes(now).await?)
    }

    /// How many playlists on a service are to be made, renewed or removed,
    /// but for new ones of suspended members; `None` if nobody has mixes
    /// there, nor waits for an edition they kept.
    pub async fn playlists_to_write(&self, service_id: i64) -> Result<Option<u32>, DbError> {
        let (kept, open): (i64, i64) = sqlx::query_as(
            "SELECT count(*), count(*) FILTER (WHERE iif(edition_id IS NULL,
                 playlist_id IS NOT NULL OR pending IS NOT NULL,
                 (pending IS NOT NULL OR written_edition_id IS NOT edition_id)
                     AND EXISTS (SELECT 1 FROM member m
                         WHERE m.id = mix_target.member_id AND m.status = 'active')))
             FROM mix_target
             WHERE service_instance_id = ? AND state = 'kept' AND released_at IS NULL",
        )
        .bind(service_id)
        .fetch_one(&self.pool)
        .await?;
        let to_keep = self.kept_mixes_to_write(service_id).await?;
        Ok((kept + to_keep > 0).then(|| u32::try_from(open + to_keep).unwrap_or(u32::MAX)))
    }

    /// Take the next target that is due, on none of the services `except`.
    /// Until it is finished, or for ten minutes, nobody else gets it.
    pub async fn claim_mix_target(
        &self,
        except: &[i64],
        now: DateTime<Utc>,
    ) -> Result<Option<MixTarget>, DbError> {
        let row: Option<TargetRow> = sqlx::query_as(CLAIM)
            .bind(ts(now))
            .bind(ts(now + HELD_FOR))
            .bind(serde_json::to_string(except)?)
            .fetch_optional(&self.pool)
            .await?;
        row.map(TryInto::try_into).transpose()
    }

    async fn store_target(
        &self,
        target: &MixTarget,
        finished: bool,
        next: Option<DateTime<Utc>>,
    ) -> Result<bool, DbError> {
        let json = |content: Option<&Content>| {
            let tracks = content.map(|content| &content.tracks);
            tracks.map(serde_json::to_string).transpose()
        };
        let (written, pending) = (target.written.as_ref(), target.pending.as_ref());
        let namesakes = (!target.namesakes.is_empty())
            .then(|| serde_json::to_string(&target.namesakes))
            .transpose()?;
        let saved = sqlx::query(SAVE)
            .bind(target.id)
            .bind(&target.busy_until)
            .bind(&target.playlist_id)
            .bind(target.written_edition_id)
            .bind(written.map(|content| &content.name))
            .bind(json(written)?)
            .bind(pending.map(|content| &content.name))
            .bind(json(pending)?)
            .bind(namesakes)
            .bind(target.differs_since.map(ts))
            .bind(&target.trouble)
            .bind(finished)
            .bind(&target.check_after)
            .bind(next.map(ts))
            .bind(&target.cover.set)
            .bind(target.cover.failures)
            .bind(target.cover.not_before.map(ts))
            .execute(&self.pool)
            .await?;
        Ok(saved.rows_affected() == 1)
    }

    /// Record how the playlist stands, and go on. False if this run does not
    /// hold the target any more; it must not write to the server then.
    pub async fn save_mix_target(&self, target: &MixTarget) -> Result<bool, DbError> {
        self.store_target(target, false, None).await
    }

    /// Record how the playlist stands and look again at `next`, or at once
    /// if something was decided about it meanwhile.
    pub async fn finish_mix_target(
        &self,
        target: &MixTarget,
        next: Option<DateTime<Utc>>,
    ) -> Result<bool, DbError> {
        self.store_target(target, true, next).await
    }

    /// The playlist is the member's now, or they deleted it: Starr never
    /// touches it again. The mix is off then, unless Starr keeps it in
    /// another account.
    pub async fn end_mix_target(
        &self,
        target: &MixTarget,
        state: TargetState,
    ) -> Result<bool, DbError> {
        let mut tx = self.begin_write().await?;
        let ended: Option<(bool,)> = sqlx::query_as(
            "UPDATE mix_target SET state = ?3, edition_id = NULL, withdrawn_edition_id = NULL, shortage = NULL,
                 playlist_id = NULL, written_edition_id = NULL,
                 written_name = coalesce(written_name, pending_name), written = NULL,
                 pending_name = NULL, pending = NULL, namesakes = NULL, differs_since = NULL,
                 trouble = NULL, cover = NULL, cover_failures = 0, cover_after = NULL,
                 check_after = NULL, busy_until = NULL
             WHERE id = ?1 AND busy_until = ?2
             RETURNING EXISTS (SELECT 1 FROM mix m JOIN mix_setting s ON s.member_id = m.member_id
                 WHERE m.member_id = mix_target.member_id AND m.family = mix_target.family
                     AND m.enabled = 1)",
        )
        .bind(target.id)
        .bind(&target.busy_until)
        .bind(state.as_str())
        .fetch_optional(&mut *tx)
        .await?;
        match ended {
            None => return Ok(false),
            // Turned off anyway: nothing to tell.
            Some((false,)) => {
                sqlx::query("DELETE FROM mix_target WHERE id = ?")
                    .bind(target.id)
                    .execute(&mut *tx)
                    .await?;
            }
            Some((true,)) => {
                sqlx::query(
                    "UPDATE mix SET enabled = 0 WHERE member_id = ?1 AND family = ?2
                         AND NOT EXISTS (SELECT 1 FROM mix_target t
                             WHERE t.member_id = ?1 AND t.family = ?2 AND t.state = 'kept'
                                 AND t.released_at IS NULL)",
                )
                .bind(target.member_id)
                .bind(&target.family)
                .execute(&mut *tx)
                .await?;
            }
        }
        tx.commit().await?;
        Ok(true)
    }

    /// There is no playlist of Starr's any more. The target goes, unless the
    /// mix is still on.
    pub async fn mix_playlist_removed(
        &self,
        target: &MixTarget,
        now: DateTime<Utc>,
    ) -> Result<bool, DbError> {
        let mut tx = self.begin_write().await?;
        let removed = sqlx::query(
            "UPDATE mix_target SET playlist_id = NULL, written_edition_id = NULL,
                 written_name = NULL, written = NULL, pending_name = NULL, pending = NULL,
                 namesakes = NULL, differs_since = NULL, trouble = NULL, cover = NULL,
                 cover_failures = 0, cover_after = NULL, busy_until = NULL,
                 check_after = iif(edition_id IS NULL, NULL, ?3)
             WHERE id = ?1 AND busy_until = ?2",
        )
        .bind(target.id)
        .bind(&target.busy_until)
        .bind(ts(now))
        .execute(&mut *tx)
        .await?
        .rows_affected()
            == 1;
        if removed {
            sqlx::query(
                "DELETE FROM mix_target WHERE id = ? AND edition_id IS NULL AND NOT EXISTS
                     (SELECT 1 FROM mix m JOIN mix_setting s ON s.member_id = m.member_id
                      WHERE m.member_id = mix_target.member_id
                          AND m.family = mix_target.family AND m.enabled = 1)",
            )
            .bind(target.id)
            .execute(&mut *tx)
            .await?;
        }
        tx.commit().await?;
        Ok(removed)
    }

    /// A service does not take anything at the moment: its targets that are
    /// due wait until `next`.
    pub async fn postpone_playlists(
        &self,
        service_id: i64,
        code: &str,
        now: DateTime<Utc>,
        next: DateTime<Utc>,
    ) -> Result<u64, DbError> {
        let postponed = sqlx::query(concat!(
            "UPDATE mix_target SET trouble = ?3, check_after = ?4
             WHERE service_instance_id = ?2 AND ",
            due!()
        ))
        .bind(ts(now))
        .bind(service_id)
        .bind(code)
        .bind(ts(next))
        .execute(&self.pool)
        .await?;
        let kept = crate::kept_mixes::postpone(self, service_id, code, now, next).await?;
        Ok(postponed.rows_affected() + kept)
    }

    /// Whose the target's account is.
    pub async fn mix_target_owner(&self, target: &MixTarget) -> Result<TargetOwner, DbError> {
        self.playlist_owner(target.member_id, target.service_id, &target.owner_id)
            .await
    }

    pub(crate) async fn playlist_owner(
        &self,
        member_id: Option<i64>,
        service_id: i64,
        owner_id: &str,
    ) -> Result<TargetOwner, DbError> {
        let status: Option<(String, bool)> = match member_id {
            Some(id) => {
                sqlx::query_as(
                    "SELECT status, EXISTS (SELECT 1 FROM member_deletion d
                         WHERE d.member_id = member.id AND d.tombstoned_at IS NOT NULL)
                     FROM member WHERE id = ?",
                )
                .bind(id)
                .fetch_optional(&self.pool)
                .await?
            }
            None => None,
        };
        // An account the server did not list the last time may be gone, and
        // its playlists with it, or have another ID now.
        let listed = self.is_listed(service_id, owner_id).await?;
        let owner = self.account_owner(service_id, owner_id).await?;
        Ok(TargetOwner {
            active: status
                .as_ref()
                .is_some_and(|(status, _)| status == "active"),
            ended: status.is_none_or(|(_, tombstoned)| tombstoned),
            account: match owner {
                None => AccountOwner::Nobodys,
                owner if owner == member_id && listed => AccountOwner::Theirs,
                owner if owner == member_id => AccountOwner::Unlisted,
                Some(_) => AccountOwner::SomebodyElses,
            },
        })
    }

    /// Whether the server listed the target's account under its ID in a
    /// listing that began after `since`; `None` if it did not list it the
    /// last time.
    pub async fn owner_listed_since(
        &self,
        target: &MixTarget,
        since: DateTime<Utc>,
    ) -> Result<Option<bool>, DbError> {
        let row: Option<(String,)> = sqlx::query_as(
            "SELECT last_seen FROM remote_account WHERE service_instance_id = ? AND remote_id = ?
                 AND missing_runs = 0 AND gone_since IS NULL",
        )
        .bind(target.service_id)
        .bind(&target.owner_id)
        .fetch_optional(&self.pool)
        .await?;
        row.map(|(seen,)| Ok(parse_ts(&seen)? > since)).transpose()
    }

    /// The accounts of a service were listed (the listing began at `at`):
    /// what waited for that is due. How many.
    pub async fn accounts_listed(
        &self,
        service_id: i64,
        at: DateTime<Utc>,
    ) -> Result<u64, DbError> {
        let due = sqlx::query(
            "UPDATE mix_target SET check_after = ?2
             WHERE service_instance_id = ?1 AND trouble IN (?3, ?4) AND check_after > ?2",
        )
        .bind(service_id)
        .bind(ts(at))
        .bind(ACCOUNT_UNLISTED)
        .bind(ACCOUNT_UNCLEAR)
        .execute(&self.pool)
        .await?;
        let kept = crate::kept_mixes::accounts_listed(self, service_id, at).await?;
        Ok(due.rows_affected() + kept)
    }

    /// An edition; `None` if it was deleted meanwhile.
    pub async fn mix_edition(&self, id: i64) -> Result<Option<StoredEdition>, DbError> {
        let row: Option<EditionRow> = sqlx::query_as(
            "SELECT id, built_at, seed, about, tracks, replaces, shortened
             FROM mix_edition WHERE id = ?",
        )
        .bind(id)
        .fetch_optional(&self.pool)
        .await?;
        row.map(StoredEdition::from_row).transpose()
    }

    /// The tracks with these row ids.
    pub async fn playlist_tracks(
        &self,
        ids: &[i64],
    ) -> Result<HashMap<i64, PlaylistTrack>, DbError> {
        let rows: Vec<(i64, String, bool)> = sqlx::query_as(
            "SELECT id, remote_id, missing_since IS NULL AND gone_since IS NULL FROM track
             WHERE id IN (SELECT value FROM json_each(?))",
        )
        .bind(serde_json::to_string(ids)?)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows
            .into_iter()
            .map(|(id, remote_id, present)| {
                let track = PlaylistTrack {
                    id,
                    remote_id,
                    present,
                };
                (id, track)
            })
            .collect())
    }

    /// The rows of the tracks with these IDs of the server.
    pub async fn track_rows(
        &self,
        service_id: i64,
        remote_ids: &[String],
    ) -> Result<HashMap<String, i64>, DbError> {
        let rows: Vec<(String, i64)> = sqlx::query_as(
            "SELECT remote_id, id FROM track WHERE service_instance_id = ?
                 AND remote_id IN (SELECT value FROM json_each(?))",
        )
        .bind(service_id)
        .bind(serde_json::to_string(remote_ids)?)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows.into_iter().collect())
    }

    /// The services with a playlist that differs in a way only a newer
    /// complete list of their tracks can explain.
    pub async fn playlists_wait_for_tracks(&self) -> Result<Vec<i64>, DbError> {
        let rows: Vec<(i64,)> = sqlx::query_as(
            "SELECT DISTINCT t.service_instance_id FROM mix_target t
             LEFT JOIN track_listing l ON l.service_instance_id = t.service_instance_id
             WHERE t.differs_since >= coalesce(l.completed_at, '') AND t.released_at IS NULL
                 AND t.trouble IS NOT ?
             ORDER BY 1",
        )
        .bind(ACCOUNT_UNCLEAR)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows.into_iter().map(|(id,)| id).collect())
    }
}

#[cfg(test)]
#[path = "mixes_tests.rs"]
#[allow(clippy::unwrap_used)]
pub(crate) mod tests;
