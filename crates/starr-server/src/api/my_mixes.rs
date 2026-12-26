//! A member's own mixes: `/api/v1/me/mixes` (turn on and off, how they
//! stand), `/me/mixes/{family}` (one kind), the `/cover` and `/tracks` of one
//! of its mixes, and `/keep` for the edition of it the member sees. The
//! worker builds them (`mixes.build`) and keeps them as playlists in the
//! member's account on the music server (`playlists.write`).
//!
//! Only for the member, like their plays ([`super::my_plays`]): an admin
//! session is refused, and the audit log says that mixes were turned on or
//! off, never what is in them.

use std::collections::HashMap;

use axum::Json;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use starr_core::auth::SubjectKind;
use starr_core::jobs::Trigger;
use starr_core::language::Language;
use starr_core::listening::TimeZone;
use starr_db::kept_mixes::{KeptState, KeptView, NewKept};
use starr_db::mix_statements::StatementKind;
use starr_db::mixes::{MixSetting, MixView, StoredEdition, TargetState, TurnedOn};
use starr_db::tracks::StoredTrack;
use starr_db::{Database, DbError};
use starr_mix::{
    About, Family, MIN_ARTISTS, MIN_CENTRE_PLAYS, MIN_CENTRE_SONGS, MIN_PLAYS, MIN_TOGETHER,
    NoLead, Occasion, PartOfDay, Period, Reason, TooLittleMeasured,
};
use starr_worker::mixes::{self, Shortage};
use starr_worker::{audio_analysis, mix_covers, playlists};
use utoipa::ToSchema;

use super::common;
use super::error::{ApiError, ErrorBody};
use super::images::not_modified;
use super::my_listening::time_zone;
use super::my_mix_statements::{MixArtist, credited};
use crate::AppState;
use crate::auth::MemberSession;

/// Whether Starr can keep mixes for the member.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum MixAvailability {
    Available,
    /// The member does not have music in Starr.
    NoMusic,
    /// No connected music server that Starr can keep playlists on.
    NoServer,
    /// The member has no account there that Starr knows of.
    NoAccount,
}

/// A kind of mix.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum MixFamily {
    /// What they keep playing at the moment.
    OnRepeat,
    /// What they played in an earlier time.
    BackThen,
    /// What they play at this time of the day.
    YourDay,
    /// Up to five, one for each corner of their taste, new every day. Each
    /// has its own `slot`; they are turned on and off together.
    YourMixes,
    /// Songs in the library they never played, another selection every week.
    NeverHeard,
    /// An artist they play a lot and those they play beside them, another
    /// artist every week.
    AroundArtist,
    /// Calm songs, most of which they play, another selection every week.
    WindDown,
    /// The same for a party.
    Party,
    /// The same for sport.
    Sport,
}

impl From<Family> for MixFamily {
    fn from(family: Family) -> Self {
        match family {
            Family::OnRepeat => Self::OnRepeat,
            Family::BackThen => Self::BackThen,
            Family::YourDay => Self::YourDay,
            Family::YourMix(_) => Self::YourMixes,
            Family::NeverHeard => Self::NeverHeard,
            Family::AroundArtist => Self::AroundArtist,
            Family::Occasion(Occasion::WindDown) => Self::WindDown,
            Family::Occasion(Occasion::Party) => Self::Party,
            Family::Occasion(Occasion::Sport) => Self::Sport,
        }
    }
}

impl MixFamily {
    /// Its mixes as the engine and the database know them.
    fn families(self) -> Vec<Family> {
        Family::ALL
            .into_iter()
            .filter(|family| Self::from(*family) == self)
            .collect()
    }
}

/// The slot of a family's mix: `None` of a kind that has one.
fn slot_of(family: Family) -> Option<u8> {
    match family {
        Family::YourMix(slot) => Some(slot.number()),
        Family::OnRepeat
        | Family::BackThen
        | Family::YourDay
        | Family::NeverHeard
        | Family::AroundArtist
        | Family::Occasion(_) => None,
    }
}

/// How a mix stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum MixState {
    Off,
    /// On; the playlist is still to come.
    Waiting,
    /// The playlist is in the member's account.
    InApp,
    /// On, but there is too little to make one of: see `shortage`.
    TooLittle,
    /// The member changed the playlist, so it is theirs. The mix is off.
    LetGo,
    /// The member deleted the playlist. The mix is off.
    Deleted,
    /// Off; the playlist is still to be removed.
    Removing,
}

/// What is missing for a mix: `plays` and `artists`, or `tracks`, or of
/// "Around an artist" `noLead`, or of one for an occasion `measured`.
#[derive(Debug, Clone, Copy, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct MixShortage {
    /// What the member heard of the tracks in the library.
    plays: Option<MixFigure>,
    artists: Option<MixFigure>,
    /// Tracks that fit this mix.
    tracks: Option<MixFigure>,
    no_lead: Option<MixNoLead>,
    /// Songs in the library of which Starr knows how they sound.
    measured: Option<MixFigure>,
}

/// Why no artist can lead "Around an artist".
#[derive(Debug, Clone, Copy, Serialize, ToSchema)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum MixNoLead {
    /// No artist has as many songs in the library and as many plays by the
    /// member.
    TooSmall {
        #[serde(rename = "songsNeeded")]
        songs_needed: usize,
        #[serde(rename = "playsNeeded")]
        plays_needed: u32,
    },
    /// Some have, but none of them has another artist beside them in as many
    /// listening sessions.
    Alone {
        #[serde(rename = "sessionsNeeded")]
        sessions_needed: u32,
    },
}

impl From<NoLead> for MixNoLead {
    fn from(why: NoLead) -> Self {
        match why {
            NoLead::TooSmall => Self::TooSmall {
                songs_needed: MIN_CENTRE_SONGS,
                plays_needed: MIN_CENTRE_PLAYS,
            },
            NoLead::Alone => Self::Alone {
                sessions_needed: MIN_TOGETHER,
            },
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct MixFigure {
    found: usize,
    needed: usize,
}

impl From<Shortage> for MixShortage {
    fn from(shortage: Shortage) -> Self {
        let figure = |found, needed| Some(MixFigure { found, needed });
        let nothing = Self {
            plays: None,
            artists: None,
            tracks: None,
            no_lead: None,
            measured: None,
        };
        match shortage {
            Shortage::Heard { plays, artists } => Self {
                plays: figure(plays, MIN_PLAYS),
                artists: figure(artists, MIN_ARTISTS),
                ..nothing
            },
            Shortage::Tracks {
                no_lead: Some(why), ..
            } => Self {
                no_lead: Some(why.into()),
                ..nothing
            },
            Shortage::Tracks { found, needed, .. } => Self {
                tracks: figure(found, needed),
                ..nothing
            },
            Shortage::Measured { found, needed } => Self {
                measured: figure(found, needed),
                ..nothing
            },
        }
    }
}

/// A quarter of the member's day.
#[derive(Debug, Clone, Copy, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum MixPartOfDay {
    /// From 5 to 12.
    Morning,
    /// From 12 to 17.
    Afternoon,
    /// From 17 to 22.
    Evening,
    /// From 22 to 5.
    Night,
}

impl From<PartOfDay> for MixPartOfDay {
    fn from(part: PartOfDay) -> Self {
        match part {
            PartOfDay::Morning => Self::Morning,
            PartOfDay::Afternoon => Self::Afternoon,
            PartOfDay::Evening => Self::Evening,
            PartOfDay::Night => Self::Night,
        }
    }
}

/// Year, and the month (from 1) unless it is the whole year.
const fn year_and_month(period: Period) -> (i32, Option<u32>) {
    match period {
        Period::Year(year) => (year, None),
        Period::Month { year, month } => (year, Some(month)),
    }
}

/// Unix seconds as stored; a time out of range is none of ours.
fn instant(seconds: i64) -> DateTime<Utc> {
    DateTime::from_timestamp(seconds, 0).unwrap_or_default()
}

/// Why a mix exists, for the page to put into words.
#[derive(Serialize, ToSchema)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum MixAbout {
    /// What the member played again and again, of their latest plays: so
    /// many, the first of them then.
    OnRepeat { since: DateTime<Utc>, plays: u32 },
    /// What they played in a year, or in a month (from 1) of it.
    BackThen {
        year: i32,
        month: Option<u32>,
        plays: u32,
    },
    /// What they play in this part of the day, out of so many plays in it.
    YourDay { part: MixPartOfDay, plays: u32 },
    /// Artists they play together, with so many plays.
    YourMix { plays: u32 },
    /// Out of so many songs in the library they never played.
    NeverHeard { songs: u32 },
    /// An artist they played so often, and so many artists beside them.
    AroundArtist {
        artist: String,
        plays: u32,
        beside: u32,
    },
    /// Out of so many songs in the library that go with the occasion by
    /// their sound.
    Occasion { songs: u32 },
}

impl From<About> for MixAbout {
    fn from(about: About) -> Self {
        match about {
            About::OnRepeat { since, plays } => Self::OnRepeat {
                since: instant(since),
                plays,
            },
            About::BackThen { period, plays } => {
                let (year, month) = year_and_month(period);
                Self::BackThen { year, month, plays }
            }
            About::YourDay { part, plays, .. } => Self::YourDay {
                part: part.into(),
                plays,
            },
            About::YourMix { plays, .. } => Self::YourMix { plays },
            About::NeverHeard { songs, .. } => Self::NeverHeard { songs },
            About::AroundArtist {
                artist,
                plays,
                beside,
            } => Self::AroundArtist {
                artist: artist.0,
                plays,
                beside,
            },
            About::Occasion { songs, .. } => Self::Occasion { songs },
        }
    }
}

/// Why a track is in a mix, for the page to put into words.
#[derive(Debug, Serialize, ToSchema)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum MixReason {
    /// Played so often since then.
    PlayedSince { since: DateTime<Utc>, plays: u32 },
    /// Played so often in a year, or in a month (from 1) of it.
    PlayedIn {
        year: i32,
        month: Option<u32>,
        plays: u32,
    },
    /// Played so often in that part of the day.
    PlayedAt { part: MixPartOfDay, plays: u32 },
    /// Its leading artist was played so often in that part of the day, the
    /// track itself once at most.
    ArtistPlayedAt { part: MixPartOfDay, plays: u32 },
    /// Played so often, the last time then.
    PlayedLast { plays: u32, last: DateTime<Utc> },
    /// Never played, but its leading artist was, so often.
    ArtistPlayed { plays: u32 },
    /// Never played, but a guest on it was, so often.
    GuestPlayed { plays: u32 },
    /// Never played, but its genre was, so often.
    GenrePlayed { plays: u32 },
    /// Played so often (or never), by an artist played beside the one the mix
    /// is around in so many listening sessions.
    Beside { sessions: u32, plays: u32 },
}

impl From<Reason> for MixReason {
    fn from(reason: Reason) -> Self {
        match reason {
            Reason::PlayedSince { since, plays } => Self::PlayedSince {
                since: instant(since),
                plays,
            },
            Reason::PlayedIn { period, plays } => {
                let (year, month) = year_and_month(period);
                Self::PlayedIn { year, month, plays }
            }
            Reason::PlayedAt { part, plays } => Self::PlayedAt {
                part: part.into(),
                plays,
            },
            Reason::ArtistPlayedAt { part, plays } => Self::ArtistPlayedAt {
                part: part.into(),
                plays,
            },
            Reason::PlayedLast { plays, last } => Self::PlayedLast {
                plays,
                last: instant(last),
            },
            Reason::ArtistPlayed { plays } => Self::ArtistPlayed { plays },
            Reason::GuestPlayed { plays } => Self::GuestPlayed { plays },
            Reason::GenrePlayed { plays } => Self::GenrePlayed { plays },
            Reason::Beside { sessions, plays } => Self::Beside { sessions, plays },
        }
    }
}

/// A track of a mix.
#[derive(Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct MyMixTrack {
    id: i64,
    title: String,
    /// The credit as the track has it.
    artist: String,
    /// Everyone it credits, for `POST /api/v1/me/mixes/statements`; none if
    /// it names nobody ("Various Artists") or the library lost it.
    artists: Vec<MixArtist>,
    duration_ms: Option<u32>,
    /// False once the library no longer has it.
    in_library: bool,
    /// `null` if this release cannot read the stored one.
    reason: Option<MixReason>,
}

/// The tracks of one of the member's mixes.
#[derive(Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct MyMixTracks {
    /// `builtAt` of the mix they are of.
    built_at: DateTime<Utc>,
    /// In the order of the mix.
    tracks: Vec<MyMixTrack>,
}

/// One of the member's mixes.
#[derive(Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct MyMix {
    family: MixFamily,
    /// Which of the kind's mixes, from 1, for a kind that has several (Your
    /// mixes); `null` for the others. A mix keeps its slot, and so its
    /// playlist, from day to day.
    slot: Option<u8>,
    /// The member's choice; it counts while mixes are on.
    enabled: bool,
    state: MixState,
    /// Why the mix exists: of one in the app, or put together and on its way
    /// there.
    about: Option<MixAbout>,
    /// The title in the member's language; it says what the mix is about. Of
    /// a playlist the member changed or deleted, the one Starr gave it.
    title: Option<String>,
    /// When it was put together, of the same mixes as `about`.
    built_at: Option<DateTime<Utc>>,
    /// When the next one is due.
    renewed_at: Option<DateTime<Utc>>,
    /// Tracks of the playlist in the app.
    tracks: Option<u32>,
    shortage: Option<MixShortage>,
    /// Of the same mixes as `about`: another value stands for another cover, see
    /// `GET /api/v1/me/mixes/{family}/cover` (with `slot` where there is one).
    cover_version: Option<String>,
    /// The music server could not be reached or is not to be written to at
    /// the moment; Starr tries again by itself. Of a mix in the app: a newer
    /// one is ready and waits for that.
    delayed: bool,
    /// Of the edition `builtAt` names, if the member keeps it.
    kept: Option<KeptEdition>,
}

/// An edition the member keeps: a playlist of its own that Starr makes once
/// and never touches again.
#[derive(Clone, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct KeptEdition {
    state: KeptEditionState,
    /// The playlist's name in the music app.
    name: String,
    /// Of one that waits: the last attempt did not work, or the music server
    /// is not to be written to. Starr tries again by itself.
    delayed: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum KeptEditionState {
    /// On its way to the member's account.
    Waiting,
    /// It is, or was, in their account.
    Kept,
    /// The library has none of its tracks any more. The member may ask again.
    NoTracks,
    /// The music server refused it. The member may ask again.
    Refused,
}

impl From<&KeptView> for KeptEdition {
    fn from(kept: &KeptView) -> Self {
        let no_tracks = kept.trouble.as_deref() == Some(playlists::CODE_NOTHING_TO_WRITE);
        Self {
            state: match kept.state {
                KeptState::Waiting => KeptEditionState::Waiting,
                KeptState::Kept => KeptEditionState::Kept,
                KeptState::Failed if no_tracks => KeptEditionState::NoTracks,
                KeptState::Failed => KeptEditionState::Refused,
            },
            name: kept.name.clone(),
            delayed: kept.state == KeptState::Waiting && kept.trouble.is_some(),
        }
    }
}

/// Names no title: what a member listens to stays out of logs.
impl std::fmt::Debug for MyMix {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("MyMix(..)")
    }
}

/// The member's mixes.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct MyMixes {
    availability: MixAvailability,
    on: bool,
    /// Since when they are on.
    since: Option<DateTime<Utc>>,
    /// The IANA time zone their days and weeks follow.
    time_zone: Option<String>,
    /// All kinds, in the order to show them; a kind with several mixes once
    /// for each slot, in order. Without those for an occasion that there is
    /// nothing of and that cannot come, since no tracks are being measured.
    mixes: Vec<MyMix>,
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct MixTimeZone {
    /// IANA name of the browser's time zone, e.g. `Europe/Vienna`.
    time_zone: String,
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SetMix {
    enabled: bool,
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct KeepEdition {
    /// `builtAt` of the edition the member sees.
    built_at: DateTime<Utc>,
}

#[derive(Debug, Deserialize)]
pub struct SlotQuery {
    slot: Option<u8>,
}

async fn availability(state: &AppState, member: i64) -> Result<MixAvailability, DbError> {
    let db = &state.db;
    Ok(if !mixes::may_have_music(db, member).await? {
        MixAvailability::NoMusic
    } else if mixes::services(db).await?.is_empty() {
        MixAvailability::NoServer
    } else if mixes::accounts(db, member).await?.is_empty() {
        MixAvailability::NoAccount
    } else {
        MixAvailability::Available
    })
}

/// A member's mixes as stored.
struct Stored {
    setting: Option<MixSetting>,
    families: Vec<String>,
    views: Vec<MixView>,
    kept: Vec<KeptView>,
    language: Language,
}

impl Stored {
    async fn of(state: &AppState, member: i64) -> Result<Self, DbError> {
        let db = &state.db;
        let language = db.ui_language(SubjectKind::Member, member).await?;
        Ok(Self {
            setting: db.mix_setting(member).await?,
            families: db.mix_families(member).await?,
            views: db.mix_views(member).await?,
            kept: db.kept_mixes(member).await?,
            language: Language::or_default(language.as_deref()),
        })
    }

    /// The music server an edition of the views is for.
    fn service_of(&self, edition: &StoredEdition) -> Option<i64> {
        let mut views = self.views.iter();
        let shows = |view: &&MixView| view.edition.as_ref().is_some_and(|e| e.id == edition.id);
        views.find(shows).map(|view| view.service_id)
    }

    /// The edition of a view, if the member keeps it.
    fn kept(&self, view: &MixView, edition: &StoredEdition) -> Option<KeptEdition> {
        let kept = self.kept.iter().find(|kept| {
            kept.family == view.family
                && kept.service_id == view.service_id
                && kept.owner_id == view.owner_id
                && kept.built_at == edition.built_at
        });
        kept.map(Into::into)
    }

    /// How the mix stands and where; with accounts on several servers, in
    /// the one where it is furthest along.
    fn mix(&self, family: Family) -> (MyMix, Option<&StoredEdition>) {
        let enabled = self.families.iter().any(|name| name == family.as_str());
        let on = self.setting.is_some() && enabled;
        let best = self
            .views
            .iter()
            .filter(|view| view.family == family.as_str())
            .map(|view| my_mix(family, enabled, on, view, self))
            .min_by_key(|(mix, _)| rank(mix.state));
        best.unwrap_or_else(|| {
            let mix = MyMix {
                family: family.into(),
                slot: slot_of(family),
                enabled,
                state: if on { MixState::Waiting } else { MixState::Off },
                about: None,
                title: None,
                built_at: None,
                renewed_at: None,
                tracks: None,
                shortage: None,
                cover_version: None,
                delayed: false,
                kept: None,
            };
            (mix, None)
        })
    }
}

/// Whether there can be mixes for an occasion, which go by how the tracks
/// sound. A member can do nothing about it, so one that cannot come is not
/// shown to them.
struct Sounds {
    /// Tracks are measured: the analysis is on and a music server hands out
    /// its files.
    coming: bool,
    /// Enough of them are, so that there can be mixes without any more.
    enough: bool,
}

impl Sounds {
    async fn of(db: &Database) -> Result<Self, DbError> {
        let setting = db.analysis_setting().await?;
        let services = audio_analysis::services(db).await?;
        let coming = setting.on && !services.is_empty();
        let mut enough = false;
        if !coming {
            for id in services {
                let counts = db.sound_counts(id, audio_analysis::ANALYSER, setting.length());
                let counts = counts.await?;
                let size = |n: u64| usize::try_from(n).unwrap_or(usize::MAX);
                // Tracks for songs: near enough, a mix says itself what it
                // is short of.
                let share = TooLittleMeasured {
                    measured: size(counts.measured),
                    songs: size(counts.total),
                };
                enough |= share.measured >= share.needed();
            }
        }
        Ok(Self { coming, enough })
    }

    fn allow(&self, mix: &MyMix) -> bool {
        let nothing = match mix.state {
            MixState::Off | MixState::TooLittle => true,
            MixState::Waiting => mix.built_at.is_none(),
            MixState::InApp | MixState::LetGo | MixState::Deleted | MixState::Removing => false,
        };
        let too_few = mix.shortage.is_some_and(|short| short.measured.is_some());
        self.coming || !nothing || (self.enough && !too_few)
    }
}

async fn my_mixes(state: &AppState, member: i64) -> Result<MyMixes, ApiError> {
    let stored = Stored::of(state, member).await?;
    let setting = stored.setting.as_ref();
    let sounds = Sounds::of(&state.db).await?;
    let mixes = Family::ALL.into_iter().filter_map(|family| {
        let mix = stored.mix(family).0;
        (!matches!(family, Family::Occasion(_)) || sounds.allow(&mix)).then_some(mix)
    });
    Ok(MyMixes {
        availability: availability(state, member).await?,
        on: setting.is_some(),
        since: setting.map(|setting| setting.since),
        time_zone: setting.map(|setting| setting.time_zone.clone()),
        mixes: mixes.collect(),
    })
}

const fn rank(state: MixState) -> u8 {
    match state {
        MixState::InApp => 0,
        MixState::Removing => 1,
        MixState::Waiting => 2,
        MixState::TooLittle => 3,
        MixState::LetGo => 4,
        MixState::Deleted => 5,
        MixState::Off => 6,
    }
}

/// How a mix stands in one account, and the edition to show of it: the one in
/// the app, or else the one on its way there.
fn my_mix<'a>(
    family: Family,
    enabled: bool,
    on: bool,
    view: &'a MixView,
    stored: &Stored,
) -> (MyMix, Option<&'a StoredEdition>) {
    let language = stored.language;
    let shortage: Option<Shortage> = view
        .shortage
        .as_deref()
        .and_then(|shortage| serde_json::from_str(shortage).ok());
    let state = match view.state {
        TargetState::LetGo => MixState::LetGo,
        TargetState::Deleted => MixState::Deleted,
        TargetState::Kept if !on => {
            if view.in_app {
                MixState::Removing
            } else {
                MixState::Off
            }
        }
        TargetState::Kept if shortage.is_some() => MixState::TooLittle,
        TargetState::Kept if view.in_app => MixState::InApp,
        TargetState::Kept => MixState::Waiting,
    };
    let in_app = state == MixState::InApp;
    let edition = view
        .edition
        .as_ref()
        .filter(|_| in_app || state == MixState::Waiting);
    let about = edition.and_then(mixes::about);
    let title = match state {
        MixState::LetGo | MixState::Deleted | MixState::Removing => view.written_name.clone(),
        MixState::InApp => about
            .as_ref()
            .map(|about| about.title(language))
            .or_else(|| view.written_name.clone()),
        MixState::Waiting => about.as_ref().map(|about| about.title(language)),
        MixState::Off | MixState::TooLittle => None,
    };
    let zone = stored
        .setting
        .as_ref()
        .and_then(|setting| TimeZone::parse(&setting.time_zone));
    let renewed_at = edition.zip(zone).and_then(|(edition, zone)| {
        DateTime::from_timestamp(family.renewed_at(&zone, edition.built_at.timestamp()), 0)
    });
    let mix = MyMix {
        family: family.into(),
        slot: slot_of(family),
        enabled,
        state,
        title,
        built_at: edition.map(|edition| edition.built_at),
        renewed_at,
        tracks: view.written_tracks.filter(|_| in_app),
        shortage: shortage
            .filter(|_| state == MixState::TooLittle)
            .map(Into::into),
        cover_version: edition.filter(|_| about.is_some()).map(|edition| {
            let built_at = edition.built_at.timestamp_millis();
            format!("{built_at}-{}", language.code())
        }),
        about: about.map(Into::into),
        delayed: view.trouble.as_deref().is_some_and(playlists::is_held_up)
            && (matches!(state, MixState::Waiting | MixState::Removing) || (in_app && view.newer)),
        kept: edition.and_then(|edition| stored.kept(view, edition)),
    };
    (mix, edition)
}

/// The logged-in member's mixes: whether Starr can keep any for them, what
/// they turned on, and how each one stands.
#[utoipa::path(get, path = "/api/v1/me/mixes", tag = "me",
    responses(
        (status = 200, body = MyMixes),
        (status = 401, description = "`auth.unauthenticated`", body = ErrorBody),
        (status = 403, description = "`auth.forbidden` (admin session)", body = ErrorBody),
    ))]
pub async fn get_my_mixes(
    MemberSession(session): MemberSession,
    State(state): State<AppState>,
) -> Result<Json<MyMixes>, ApiError> {
    Ok(Json(my_mixes(&state, session.subject.id).await?))
}

/// The mix of a kind a request is about: the one in `slot`, or the first.
fn in_slot(kind: MixFamily, slot: Option<u8>) -> Option<Family> {
    kind.families()
        .into_iter()
        .find(|family| slot.is_none() || slot_of(*family) == slot)
}

/// The tracks of one of the member's mixes, each with why it is in it: of the
/// mix in their app, or put together and on its way there.
#[utoipa::path(get, path = "/api/v1/me/mixes/{family}/tracks", tag = "me",
    params(
        ("family" = MixFamily, Path, description = "Which kind of mix"),
        ("slot" = Option<u8>, Query, description = "Which of the kind's mixes, for a kind that has several (`yourMixes`); without it, the first"),
    ),
    responses(
        (status = 200, body = MyMixTracks),
        (status = 401, description = "`auth.unauthenticated`", body = ErrorBody),
        (status = 403, description = "`auth.forbidden` (admin session)", body = ErrorBody),
        (status = 404, description = "`mixes.not_found`: there is no such mix at the moment", body = ErrorBody),
    ))]
pub async fn get_mix_tracks(
    MemberSession(session): MemberSession,
    State(state): State<AppState>,
    Path(family): Path<MixFamily>,
    Query(query): Query<SlotQuery>,
) -> Result<Json<MyMixTracks>, ApiError> {
    let not_found = ApiError::NotFound("mixes.not_found");
    let Some(family) = in_slot(family, query.slot) else {
        return Err(not_found);
    };
    let stored = Stored::of(&state, session.subject.id).await?;
    let (_, edition) = stored.mix(family);
    let Some((edition, picks)) =
        edition.and_then(|edition| Some((edition, mixes::picks(edition)?)))
    else {
        return Err(not_found);
    };
    let Some(service_id) = stored.service_of(edition) else {
        return Err(not_found);
    };
    let mut artists = credited(&state, service_id, edition).await?;
    let built_at = edition.built_at;
    let ids: Vec<i64> = picks.iter().map(|(id, _)| *id).collect();
    let mut known: HashMap<i64, StoredTrack> = state
        .db
        .tracks_by_id(&ids)
        .await?
        .into_iter()
        .map(|track| (track.id, track))
        .collect();
    let tracks = picks
        .into_iter()
        .filter_map(|(id, reason)| {
            let StoredTrack { track, absence, .. } = known.remove(&id)?;
            let artists = artists.remove(&id).unwrap_or_default();
            Some(MyMixTrack {
                id,
                artists: artists.into_iter().map(|(artist, _)| artist).collect(),
                title: track.song.title,
                artist: track.song.artist,
                duration_ms: track.song.duration_ms,
                in_library: absence.gone_since.is_none(),
                reason: reason.map(Into::into),
            })
        })
        .collect();
    Ok(Json(MyMixTracks { built_at, tracks }))
}

/// Keep the edition of a mix the member sees: Starr makes a second private
/// playlist with its tracks and cover, named after the mix and the day it was
/// put together, and never touches that one again. It stays when mixes are
/// turned off.
///
/// It is made in the background, as soon as the music server can be written
/// to; `kept` of the mix says how it stands. It is the edition of `builtAt`,
/// also if the mix was renewed since, without the tracks of artists the
/// member wants in no mix. Asked again, there is still one playlist only.
#[utoipa::path(post, path = "/api/v1/me/mixes/{family}/keep", tag = "me",
    params(
        ("family" = MixFamily, Path, description = "Which kind of mix"),
        ("slot" = Option<u8>, Query, description = "Which of the kind's mixes, for a kind that has several (`yourMixes`); without it, the first"),
    ),
    request_body = KeepEdition,
    responses(
        (status = 200, body = MyMixes),
        (status = 401, description = "`auth.unauthenticated`", body = ErrorBody),
        (status = 403, description = "`auth.forbidden` (admin session)", body = ErrorBody),
        (status = 404, description = "`mixes.edition_not_found`: Starr no longer has this edition, or nothing is left of it", body = ErrorBody),
        (status = 409, description = "`mixes.unavailable`: see `availability`", body = ErrorBody),
    ))]
pub async fn keep_mix_edition(
    MemberSession(session): MemberSession,
    State(state): State<AppState>,
    Path(family): Path<MixFamily>,
    Query(query): Query<SlotQuery>,
    Json(body): Json<KeepEdition>,
) -> Result<Json<MyMixes>, ApiError> {
    let not_found = ApiError::NotFound("mixes.edition_not_found");
    let member = session.subject.id;
    let Some(family) = in_slot(family, query.slot) else {
        return Err(not_found);
    };
    if availability(&state, member).await? != MixAvailability::Available {
        return Err(ApiError::Conflict("mixes.unavailable"));
    }
    let stored = Stored::of(&state, member).await?;
    let shown = stored.mix(family).1;
    let shown = shown.filter(|edition| edition.built_at == body.built_at);
    let shown = shown.and_then(|edition| Some((edition.clone(), stored.service_of(edition)?)));
    let found = if shown.is_some() {
        shown
    } else {
        // Renewed since the page was loaded.
        let db = &state.db;
        db.mix_edition_built_at(member, family.as_str(), body.built_at)
            .await?
    };
    let Some((edition, service_id)) = found else {
        return Err(not_found);
    };
    let accounts = mixes::accounts(&state.db, member).await?;
    let Some(account) = accounts.iter().find(|one| one.service_id == service_id) else {
        return Err(ApiError::Conflict("mixes.unavailable"));
    };
    let tracks = tracks_to_keep(&state, member, service_id, &edition).await?;
    let (Some(about), false) = (mixes::about(&edition), tracks.is_empty()) else {
        return Err(not_found);
    };
    let zone = stored.setting.as_ref().map(|s| s.time_zone.as_str());
    let Some(zone) = TimeZone::parse(zone.unwrap_or("UTC")) else {
        tracing::error!("a stored time zone is unknown");
        return Err(ApiError::Internal);
    };
    let new = NewKept {
        family: family.as_str(),
        account,
        built_at: edition.built_at,
        name: &about.kept_title(stored.language, &zone, edition.built_at.timestamp()),
        language: stored.language.code(),
        seed: edition.seed,
        about: &edition.about,
        tracks: &tracks,
    };
    if state.db.keep_mix(member, new, state.clock.now()).await? {
        playlists::enqueue(&state.db, Trigger::Manual).await?;
        state.wake.notify_one();
    }
    Ok(Json(my_mixes(&state, member).await?))
}

/// An edition's tracks but for those of artists the member wants in no mix:
/// the page leaves them out from the moment they say so, the mix follows
/// later.
async fn tracks_to_keep(
    state: &AppState,
    member: i64,
    service_id: i64,
    edition: &StoredEdition,
) -> Result<Vec<i64>, ApiError> {
    let mut tracks = mixes::track_ids(edition).unwrap_or_default();
    let mut said = state.db.mix_statements(member).await?;
    said.retain(|statement| statement.kind == StatementKind::NotArtist);
    if !said.is_empty() {
        let credited = credited(state, service_id, edition).await?;
        let unwanted = |key: &String| said.iter().any(|statement| statement.artist == *key);
        tracks.retain(|id| {
            let artists = credited.get(id);
            !artists.is_some_and(|artists| artists.iter().any(|(_, key)| unwanted(key)))
        });
    }
    Ok(tracks)
}

/// The cover of one of the member's mixes, drawn on request in their
/// language. The playlist in their app gets the same one, if the music
/// server takes covers.
#[utoipa::path(get, path = "/api/v1/me/mixes/{family}/cover", tag = "me",
    params(
        ("family" = MixFamily, Path, description = "Which kind of mix"),
        ("slot" = Option<u8>, Query, description = "Which of the kind's mixes, for a kind that has several (`yourMixes`); without it, the first"),
        ("v" = Option<String>, Query, description = "`coverVersion` of the mix. It changes nothing in the answer; with it, a page loads a new cover at once"),
    ),
    responses(
        (status = 200, description = "PNG, 1000 × 1000 px; for this member's browser only (`Cache-Control: private, no-cache`, with an `ETag`)", content_type = "image/png"),
        (status = 304, description = "The browser's copy is current"),
        (status = 401, description = "`auth.unauthenticated`", body = ErrorBody),
        (status = 403, description = "`auth.forbidden` (admin session)", body = ErrorBody),
        (status = 404, description = "`mixes.cover_not_found`: there is no such mix at the moment", body = ErrorBody),
    ))]
pub async fn get_mix_cover(
    MemberSession(session): MemberSession,
    State(state): State<AppState>,
    Path(family): Path<MixFamily>,
    Query(query): Query<SlotQuery>,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    let Some(family) = in_slot(family, query.slot) else {
        return Err(ApiError::NotFound("mixes.cover_not_found"));
    };
    let stored = Stored::of(&state, session.subject.id).await?;
    let (mix, edition) = stored.mix(family);
    let Some(edition) = edition.filter(|_| mix.cover_version.is_some()) else {
        return Err(ApiError::NotFound("mixes.cover_not_found"));
    };
    let image = match mix_covers::of_edition(edition, stored.language).await {
        Ok(Some(image)) => image,
        Ok(None) => return Err(ApiError::NotFound("mixes.cover_not_found")),
        Err(err) => {
            tracing::error!(error = %err, "a cover could not be drawn");
            return Err(ApiError::Internal);
        }
    };
    let etag = format!("\"{}\"", URL_SAFE_NO_PAD.encode(Sha256::digest(&image)));
    let mut res = if not_modified(&headers, &etag) {
        StatusCode::NOT_MODIFIED.into_response()
    } else {
        ([(header::CONTENT_TYPE, "image/png")], image).into_response()
    };
    let headers = res.headers_mut();
    // Asked for anew each time: the next person at this browser may be
    // another one.
    headers.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("private, no-cache"),
    );
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    if let Ok(etag) = HeaderValue::from_str(&etag) {
        headers.insert(header::ETAG, etag);
    }
    Ok(res)
}

/// Turn mixes on: Starr builds them regularly and keeps them as private
/// playlists in the member's account on the music server. While they are on,
/// this only notes the time zone.
#[utoipa::path(put, path = "/api/v1/me/mixes", tag = "me",
    request_body = MixTimeZone,
    responses(
        (status = 200, body = MyMixes),
        (status = 401, description = "`auth.unauthenticated`", body = ErrorBody),
        (status = 403, description = "`auth.forbidden` (admin session)", body = ErrorBody),
        (status = 409, description = "`mixes.unavailable`: see `availability`", body = ErrorBody),
        (status = 422, description = "`validation.time_zone`", body = ErrorBody),
    ))]
pub async fn turn_mixes_on(
    MemberSession(session): MemberSession,
    State(state): State<AppState>,
    Json(body): Json<MixTimeZone>,
) -> Result<Json<MyMixes>, ApiError> {
    let member = session.subject.id;
    time_zone(&body.time_zone)?;
    if state.db.mix_setting(member).await?.is_none()
        && availability(&state, member).await? != MixAvailability::Available
    {
        return Err(ApiError::Conflict("mixes.unavailable"));
    }
    let families = Family::ALL.map(Family::as_str);
    let turned = state
        .db
        .turn_mixes_on(member, &body.time_zone, &families, state.clock.now())
        .await?;
    if turned == TurnedOn::Now {
        common::audit_session(&state, &session, "mixes.on", None, None).await?;
    }
    if turned != TurnedOn::Unchanged {
        mixes::enqueue(&state.db, member, Trigger::Manual).await?;
        state.wake.notify_one();
    }
    Ok(Json(my_mixes(&state, member).await?))
}

/// Note the time zone of the member's browser, so that days and weeks stay
/// theirs. Changes nothing while mixes are off.
#[utoipa::path(patch, path = "/api/v1/me/mixes", tag = "me",
    request_body = MixTimeZone,
    responses(
        (status = 200, body = MyMixes),
        (status = 401, description = "`auth.unauthenticated`", body = ErrorBody),
        (status = 403, description = "`auth.forbidden` (admin session)", body = ErrorBody),
        (status = 422, description = "`validation.time_zone`", body = ErrorBody),
    ))]
pub async fn set_mix_time_zone(
    MemberSession(session): MemberSession,
    State(state): State<AppState>,
    Json(body): Json<MixTimeZone>,
) -> Result<Json<MyMixes>, ApiError> {
    let member = session.subject.id;
    time_zone(&body.time_zone)?;
    let now = state.clock.now();
    if state
        .db
        .set_mix_time_zone(member, &body.time_zone, now)
        .await?
    {
        mixes::enqueue(&state.db, member, Trigger::Manual).await?;
        state.wake.notify_one();
    }
    Ok(Json(my_mixes(&state, member).await?))
}

/// Turn mixes off. Starr removes its playlists, except those the member
/// changed or kept: right away, or as soon as the music server can be written to.
/// Turning them off again changes nothing.
#[utoipa::path(delete, path = "/api/v1/me/mixes", tag = "me",
    responses(
        (status = 200, body = MyMixes),
        (status = 401, description = "`auth.unauthenticated`", body = ErrorBody),
        (status = 403, description = "`auth.forbidden` (admin session)", body = ErrorBody),
    ))]
pub async fn turn_mixes_off(
    MemberSession(session): MemberSession,
    State(state): State<AppState>,
) -> Result<Json<MyMixes>, ApiError> {
    let member = session.subject.id;
    if state.db.turn_mixes_off(member, state.clock.now()).await? {
        common::audit_session(&state, &session, "mixes.off", None, None).await?;
        playlists::enqueue(&state.db, Trigger::Manual).await?;
        state.wake.notify_one();
    }
    Ok(Json(my_mixes(&state, member).await?))
}

/// Turn one kind of mix on or off, all of its mixes. Turned on, it also
/// starts anew where the member changed or deleted a playlist.
#[utoipa::path(put, path = "/api/v1/me/mixes/{family}", tag = "me",
    params(("family" = MixFamily, Path, description = "Which mix")),
    request_body = SetMix,
    responses(
        (status = 200, body = MyMixes),
        (status = 401, description = "`auth.unauthenticated`", body = ErrorBody),
        (status = 403, description = "`auth.forbidden` (admin session)", body = ErrorBody),
        (status = 409, description = "`mixes.off`: turn mixes on first", body = ErrorBody),
    ))]
pub async fn set_mix(
    MemberSession(session): MemberSession,
    State(state): State<AppState>,
    Path(family): Path<MixFamily>,
    Json(body): Json<SetMix>,
) -> Result<Json<MyMixes>, ApiError> {
    let member = session.subject.id;
    let families: Vec<&str> = family.families().into_iter().map(Family::as_str).collect();
    let enabled = state.db.mix_families(member).await?;
    let changes = families
        .iter()
        .any(|family| enabled.iter().any(|name| name == family) != body.enabled);
    if !state
        .db
        .set_mix_family(member, &families, body.enabled, state.clock.now())
        .await?
    {
        return Err(ApiError::Conflict("mixes.off"));
    }
    if changes {
        common::audit_session(&state, &session, "mixes.changed", None, None).await?;
    }
    if body.enabled {
        mixes::enqueue(&state.db, member, Trigger::Manual).await?;
    } else {
        playlists::enqueue(&state.db, Trigger::Manual).await?;
    }
    state.wake.notify_one();
    Ok(Json(my_mixes(&state, member).await?))
}

/// The member's plays are deleted, and so are the mixes made of them.
pub(super) async fn end(state: &AppState, member: i64) -> Result<bool, DbError> {
    let was_on = state.db.delete_mixes(member, state.clock.now()).await?;
    playlists::enqueue(&state.db, Trigger::Manual).await?;
    state.wake.notify_one();
    Ok(was_on)
}
