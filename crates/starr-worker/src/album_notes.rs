//! `album-notes.check`: looks for the albums members noted as missing at
//! `MusicBrainz` ([`starr_core::album_notes`]), and requests those that are
//! there now for everyone who misses them.
//!
//! Looked for, the first that leads somewhere decides:
//! 1. the note's Deezer ID, by the links and mappings Starr has for opening
//!    a Deezer page ([`crate::deezer_mapping`]), then by the barcode Deezer
//!    lists;
//! 2. a barcode somebody typed;
//! 3. artist and title.
//!
//! Only 1 and 2 decide alone, and only when they lead to one album that
//! credits the note's artist. Everything else is a suggestion for an admin.
//!
//! What Deezer says is read live, compared and forgotten: it is neither
//! stored nor logged, and the search for it leaves no cache entry. Logs and
//! the report name notes by their number only.

use std::collections::{BTreeSet, HashMap};
use std::future::Future;
use std::time::Duration;

use chrono::{DateTime, TimeDelta, Utc};
use starr_adapter_deezer::Deezer;
use starr_adapter_musicbrainz::MusicBrainz;
use starr_core::adapters::AdapterError;
use starr_core::album_notes::{Released, alike, next_check};
use starr_core::catalog::{
    Catalog, CatalogDetails, CatalogEntry, CatalogRef, ExternalId, MediaKind, ReleaseType,
};
use starr_core::categories::RoleKind;
use starr_core::jobs::{Expectation, ItemOutcome, JobKind, Report, ReportItem, Trigger};
use starr_core::members::{Category, MemberStatus, RequestMode};
use starr_core::requests::{self as rules, Availability};
use starr_db::album_notes::{Candidate, FoundBy, Miss, Note, NoteState};
use starr_db::catalog::{CatalogItem, Provenance};
use starr_db::deezer::{DeezerKind, MappingMethod};
use starr_db::jobs::NewJob;
use starr_db::requests::{Actor, EventTrigger, NewRequest, RequestFollow, SourceTarget, Unit};
use starr_db::{Database, DbError};
use uuid::Uuid;

use crate::catalog::{
    AnyCatalog, CODE_CATALOG_KEY_UNAVAILABLE, CatalogAccess, CatalogOpenError, open_error_code,
};
use crate::deezer_mapping::{LinkedGroups, Resolver};
use crate::handlers::SystemJobs;
use crate::heard_artists::{Turns, is_down};
use crate::{JobContext, JobError, follows};

/// Notes looked at together: as many as one search takes barcodes.
const BATCH: u32 = 25;

/// Albums suggested for one note at a time.
const SUGGESTED: usize = 5;

/// When to try again what was held up by something passing.
const SOON: TimeDelta = TimeDelta::hours(1);

/// How long Deezer may take for one album; slower counts as away.
const DEEZER_WAIT: Duration = Duration::from_secs(5);

/// How long recorded facts hold before a request reads them again.
const METADATA_TTL: TimeDelta = TimeDelta::days(30);

const LANGUAGE: &str = "en-US";

const CHECK: Actor<'static> = Actor {
    trigger: EventTrigger::System,
    name: "album-notes.check",
};

/// Queue `album-notes.check` now.
pub async fn enqueue(db: &Database) -> Result<(), DbError> {
    let now = Utc::now();
    let kind = JobKind::AlbumNotesCheck;
    db.enqueue_job(
        &NewJob {
            kind: kind.name(),
            payload: "{}",
            unique_key: Some(&kind.unique_key()),
            trigger: Trigger::Manual,
            run_after: now,
            max_attempts: kind.spec().max_attempts,
        },
        now,
    )
    .await?;
    Ok(())
}

/// Notes wait while music is switched off.
pub(crate) async fn has_work(db: &Database) -> Result<bool, DbError> {
    Ok(db.category_state(Category::Music).await?.enabled
        && db.has_due_album_notes(Utc::now()).await?)
}

/// Why a run stops before it is through.
enum Halt {
    TimeUp,
    /// `MusicBrainz` cannot be asked now, with the code of the reason.
    Down(&'static str),
    Failed(JobError),
}

impl From<DbError> for Halt {
    fn from(err: DbError) -> Self {
        Self::Failed(err.into())
    }
}

#[derive(Default)]
struct Counts {
    checked: u64,
    found: u64,
    suggested: u64,
    requested: u64,
    /// Members whose request failed.
    failed: Vec<ReportItem>,
}

struct Check<'a> {
    ctx: &'a JobContext,
    now: DateTime<Utc>,
    mb: MusicBrainz,
    /// The service `mb` is.
    instance_id: i64,
    /// `None` while Deezer is no catalog for music, and for the rest of a run
    /// it does not answer.
    deezer: Option<Deezer>,
    deezer_away: bool,
    counts: Counts,
    /// `requests.submit` has something to do.
    submit: bool,
}

pub(crate) async fn run(ctx: &JobContext, jobs: &SystemJobs) -> Result<Report, JobError> {
    let db = &ctx.db;
    if !has_work(db).await? {
        return Ok(Report::new(
            0,
            0,
            0,
            0,
            Expectation::Met("no note is due".to_owned()),
        )?);
    }
    let (halt, counts) = match open(ctx, jobs).await? {
        Err(code) => (Some(Halt::Down(code)), Counts::default()),
        Ok((mut check, mut turns)) => {
            let halt = Box::pin(check.run(&mut turns)).await.err();
            // Requests made before the stop go out all the same.
            if check.submit {
                follows::enqueue_submit(db).await?;
            }
            (halt, check.counts)
        }
    };
    let expectation = match &halt {
        None => Expectation::Met("every note that was due was looked for".to_owned()),
        Some(Halt::TimeUp) => Expectation::Met("goes on after other jobs".to_owned()),
        Some(Halt::Down(code)) => Expectation::Unmet(format!(
            "MusicBrainz cannot be asked ({code}); what is left is looked for in an hour"
        )),
        Some(Halt::Failed(_)) => Expectation::NotApplicable,
    };
    if let Some(Halt::Failed(err)) = halt {
        return Err(err);
    }
    let failed = counts.failed.len() as u64;
    let mut report = Report::new(
        counts.checked + failed,
        counts.checked,
        failed,
        0,
        expectation,
    )?
    .with_counter("found", counts.found)
    .with_counter("suggested", counts.suggested)
    .with_counter("requested", counts.requested);
    for item in counts.failed {
        report = report.with_item(item);
    }
    Ok(if matches!(halt, Some(Halt::TimeUp)) {
        report.going_on_with("{}".to_owned())
    } else {
        report
    })
}

/// The music category's services, or why `MusicBrainz` cannot be asked.
async fn open<'a>(
    ctx: &'a JobContext,
    jobs: &SystemJobs,
) -> Result<Result<(Check<'a>, Turns), &'static str>, JobError> {
    let Some(access) = jobs.catalog.get() else {
        return Ok(Err(CODE_CATALOG_KEY_UNAVAILABLE));
    };
    let service = match access.musicbrainz_lookups(&ctx.db).await {
        Ok(service) => service,
        Err(CatalogOpenError::Db(err)) => return Err(err.into()),
        Err(err) => return Ok(Err(open_error_code(&err))),
    };
    let turns = Turns::of(&ctx.db, service.instance_id).await?;
    let check = Check {
        ctx,
        now: Utc::now(),
        mb: service.catalog,
        instance_id: service.instance_id,
        deezer: deezer(&ctx.db, access).await?,
        deezer_away: false,
        counts: Counts::default(),
        submit: false,
    };
    Ok(Ok((check, turns)))
}

/// Deezer, while it is a catalog of music and can be opened.
async fn deezer(db: &Database, access: &CatalogAccess) -> Result<Option<Deezer>, DbError> {
    let role = db
        .list_roles(Some(Category::Music))
        .await?
        .into_iter()
        .find(|r| {
            r.kind == RoleKind::Catalog
                && r.adapter_type == starr_adapter_deezer::DESCRIPTOR.type_id
        });
    let Some(role) = role else {
        return Ok(None);
    };
    match access.catalog(db, role.service_instance_id).await {
        Ok(AnyCatalog::Deezer(deezer)) => Ok(Some(deezer)),
        Ok(_) => Ok(None),
        Err(CatalogOpenError::Db(err)) => Err(err),
        Err(err) => {
            tracing::warn!(code = open_error_code(&err), "Deezer cannot be opened");
            Ok(None)
        }
    }
}

/// The albums something that identifies a note leads to.
struct Lead {
    groups: BTreeSet<Uuid>,
    by: FoundBy,
    /// How the note's Deezer ID was mapped to them.
    mapped: Option<MappingMethod>,
    /// There may be more albums than these.
    partial: bool,
}

/// What to compare a note with, for as long as it is looked at.
#[derive(Default)]
struct Sought {
    title: Option<String>,
    barcode: Option<String>,
    release_type: Option<ReleaseType>,
    /// The barcode is Deezer's, not typed.
    from_deezer: bool,
    /// Deezer would know more, but does not answer.
    away: bool,
}

impl Check<'_> {
    async fn run(&mut self, turns: &mut Turns) -> Result<(), Halt> {
        loop {
            let due = self.ctx.db.due_album_notes(self.now, BATCH).await?;
            if due.is_empty() {
                return Ok(());
            }
            let (open, found): (Vec<Note>, Vec<Note>) =
                due.into_iter().partition(|n| n.state == NoteState::Open);
            for note in &found {
                self.settle(turns, note, None).await?;
            }
            Box::pin(self.look_for(turns, &open)).await?;
        }
    }

    /// Ask `MusicBrainz` at the next turn. An error that is about the
    /// question comes back; one about the service ends the run.
    async fn ask<T>(
        &self,
        turns: &mut Turns,
        question: impl Future<Output = Result<T, AdapterError>>,
    ) -> Result<Result<T, AdapterError>, Halt> {
        if !turns.take(&self.ctx.cancel).await.map_err(Halt::Failed)? {
            return Err(Halt::TimeUp);
        }
        let answer = tokio::select! {
            () = self.ctx.cancel.cancelled() => return Err(Halt::Failed(JobError::Cancelled)),
            answer = question => answer,
        };
        match answer {
            Err(err) if is_down(&err) => Err(Halt::Down(err.code())),
            answer => Ok(answer),
        }
    }

    async fn look_for(&mut self, turns: &mut Turns, notes: &[Note]) -> Result<(), Halt> {
        let ids: Vec<i64> = notes.iter().map(|n| n.id).collect();
        let known = self.ctx.db.album_candidates(&ids).await?;
        // What an admin refused leads nowhere.
        let refused = |id: i64, lead: &Lead| {
            let known = known.get(&id).map_or(&[][..], Vec::as_slice);
            lead.groups
                .iter()
                .all(|g| known.iter().any(|c| c.refused && c.release_group == *g))
        };
        let mut leads = self.by_link(turns, notes).await?;
        leads.retain(|id, lead| !refused(*id, lead));
        let mut sought = HashMap::new();
        for note in notes.iter().filter(|n| !leads.contains_key(&n.id)) {
            sought.insert(note.id, self.sought(note).await?);
        }
        self.by_barcode(turns, &sought, &mut leads).await?;
        leads.retain(|id, lead| !refused(*id, lead));
        for note in notes {
            let sought = sought.remove(&note.id).unwrap_or_default();
            let known = known.get(&note.id).map_or(&[][..], Vec::as_slice);
            Box::pin(self.judge(turns, note, known, leads.remove(&note.id), sought)).await?;
        }
        Ok(())
    }

    /// The albums `MusicBrainz` links the notes' Deezer pages to, stored
    /// mappings first.
    async fn by_link(&self, turns: &mut Turns, notes: &[Note]) -> Result<HashMap<i64, Lead>, Halt> {
        let ids: BTreeSet<u64> = notes.iter().filter_map(|n| n.deezer_id).collect();
        let ids: Vec<u64> = ids.into_iter().collect();
        let mut groups: HashMap<u64, LinkedGroups> = self
            .ctx
            .db
            .deezer_mappings(DeezerKind::Album, &ids)
            .await?
            .into_iter()
            .filter_map(|(id, mapping)| Some((id, LinkedGroups::one(mapping.mbid?))))
            .collect();
        let unmapped: Vec<u64> = ids
            .into_iter()
            .filter(|id| !groups.contains_key(id))
            .collect();
        if !unmapped.is_empty() {
            let resolver = self.resolver();
            match self.ask(turns, resolver.groups_by_url(&unmapped)).await? {
                Ok(linked) => groups.extend(linked),
                Err(err) => {
                    tracing::warn!(code = err.code(), "links to noted albums cannot be read");
                }
            }
        }
        Ok(notes
            .iter()
            .filter_map(|note| {
                let linked = groups.get(&note.deezer_id?)?;
                let lead = Lead {
                    groups: linked.groups.clone(),
                    partial: linked.partial,
                    by: FoundBy::Deezer,
                    mapped: Some(MappingMethod::Url),
                };
                Some((note.id, lead))
            })
            .collect())
    }

    fn resolver(&self) -> Resolver<'_> {
        Resolver {
            db: &self.ctx.db,
            mb: &self.mb,
            now: self.now,
        }
    }

    /// What to look for a note by: what was typed, else what Deezer says
    /// now. Nothing while Deezer does not answer or has it no more.
    async fn sought(&mut self, note: &Note) -> Result<Sought, Halt> {
        let mut sought = Sought {
            title: note.title.clone(),
            barcode: note.barcode.clone(),
            release_type: note.release_type,
            from_deezer: false,
            away: false,
        };
        let Some(id) = note.deezer_id else {
            return Ok(sought);
        };
        if sought.title.is_some() && sought.barcode.is_some() {
            return Ok(sought);
        }
        let Some(deezer) = &self.deezer else {
            sought.away = self.deezer_away;
            return Ok(sought);
        };
        let album = tokio::select! {
            () = self.ctx.cancel.cancelled() => return Err(Halt::Failed(JobError::Cancelled)),
            album = tokio::time::timeout(DEEZER_WAIT, deezer.album(id)) => album,
        };
        match album {
            Ok(Ok(album)) => {
                if sought.barcode.is_none() {
                    sought.barcode = album.upc;
                    sought.from_deezer = true;
                }
                let entry = album.details.entry;
                let facts = entry.album.as_ref();
                if sought.title.is_none() {
                    sought.release_type = facts.and_then(|f| f.primary_type);
                }
                sought.title.get_or_insert(entry.title);
            }
            Ok(Err(err)) if !is_down(&err) => {
                tracing::debug!(note = note.id, code = err.code(), "Deezer cannot say more");
            }
            // The others are not kept waiting for it.
            Ok(Err(_)) | Err(_) => {
                tracing::debug!(note = note.id, "Deezer does not answer; not asked again");
                self.deezer = None;
                self.deezer_away = true;
                sought.away = true;
            }
        }
        Ok(sought)
    }

    async fn by_barcode(
        &self,
        turns: &mut Turns,
        sought: &HashMap<i64, Sought>,
        leads: &mut HashMap<i64, Lead>,
    ) -> Result<(), Halt> {
        let barcodes: BTreeSet<&String> =
            sought.values().filter_map(|s| s.barcode.as_ref()).collect();
        if barcodes.is_empty() {
            return Ok(());
        }
        let barcodes: Vec<String> = barcodes.into_iter().cloned().collect();
        let question = self.mb.barcode_release_groups(&barcodes);
        let groups = match self.ask(turns, question).await? {
            Ok(groups) => groups,
            Err(err) => {
                tracing::warn!(
                    code = err.code(),
                    "barcodes of noted albums cannot be searched for"
                );
                return Ok(());
            }
        };
        for (id, sought) in sought {
            let found = sought.barcode.as_ref().and_then(|b| groups.get(b));
            if let Some(groups) = found.filter(|g| !g.is_empty()) {
                let lead = Lead {
                    groups: groups.clone(),
                    by: if sought.from_deezer {
                        FoundBy::Deezer
                    } else {
                        FoundBy::Barcode
                    },
                    mapped: sought.from_deezer.then_some(MappingMethod::Barcode),
                    partial: false,
                };
                leads.insert(*id, lead);
            }
        }
        Ok(())
    }

    /// Decide what `lead` and `sought` make of an open note with the albums
    /// `known` suggested or refused already.
    async fn judge(
        &mut self,
        turns: &mut Turns,
        note: &Note,
        known: &[Candidate],
        lead: Option<Lead>,
        sought: Sought,
    ) -> Result<(), Halt> {
        let db = &self.ctx.db;
        let new = |group: &Uuid| known.iter().all(|c| c.release_group != *group);
        let mut suggestions = Vec::new();
        if let Some(lead) = &lead {
            let single = lead.groups.len() == 1 && !lead.partial;
            let wanted = lead
                .groups
                .iter()
                .filter(|g| single || new(g))
                .take(SUGGESTED);
            for group in wanted {
                let details = match self.album(turns, *group).await? {
                    Ok(details) => details,
                    Err(err) => {
                        tracing::warn!(
                            note = note.id,
                            code = err.code(),
                            "an album cannot be read"
                        );
                        if lead.mapped.is_some() && matches!(err, AdapterError::NotFound(_)) {
                            // Its link is asked for anew next time.
                            db.forget_deezer_mbid(DeezerKind::Album, *group).await?;
                        }
                        continue;
                    }
                };
                let Some(album) = candidate(&details.entry, lead.by) else {
                    continue;
                };
                let theirs = details
                    .external_ids
                    .contains(&ExternalId::MbArtist(note.artist));
                // Under the ID it has now: merged albums keep their old ones.
                let refused = known
                    .iter()
                    .any(|c| c.refused && c.release_group == album.release_group);
                if single && theirs && !refused {
                    return self.found(turns, note, lead, &album, details).await;
                }
                if new(&album.release_group) {
                    suggestions.push(album);
                }
            }
        }
        if lead.is_none()
            && let Some(title) = sought.title
        {
            match self
                .ask(turns, self.mb.albums_titled(note.artist, &title))
                .await?
            {
                Ok(albums) => {
                    let mut albums: Vec<Candidate> = albums
                        .iter()
                        .filter(|album| alike(&title, &album.title))
                        .filter_map(|album| candidate(album, FoundBy::Title))
                        .collect();
                    let refused = |c: &Candidate| {
                        let mut known = known.iter();
                        known.any(|k| k.refused && k.release_group == c.release_group)
                    };
                    let possible: Vec<Candidate> = albums
                        .iter()
                        .filter(|c| !refused(c))
                        // An EP or single of the same name is not it.
                        .filter(|c| {
                            c.release_type.is_none()
                                || sought.release_type.is_none()
                                || c.release_type == sought.release_type
                        })
                        .cloned()
                        .collect();
                    if !db.followed_instead(note, &possible, self.now).await? {
                        self.counts.checked += 1;
                        return Ok(());
                    }
                    albums.retain(|c| new(&c.release_group));
                    albums.truncate(SUGGESTED);
                    suggestions = albums;
                }
                Err(err) => {
                    tracing::warn!(
                        note = note.id,
                        code = err.code(),
                        "a title cannot be searched for"
                    );
                }
            }
        }
        if !suggestions.is_empty() {
            self.counts.suggested += 1;
            db.suggest_albums(note, &suggestions, self.now).await?;
        }
        self.counts.checked += 1;
        let next = if sought.away {
            self.now + SOON
        } else {
            next_check(note.created_at, self.now)
        };
        db.album_note_checked(note, next).await?;
        Ok(())
    }

    async fn album(
        &self,
        turns: &mut Turns,
        group: Uuid,
    ) -> Result<Result<CatalogDetails, AdapterError>, Halt> {
        let title = reference(MediaKind::Album, group);
        self.ask(turns, self.mb.details(&title, LANGUAGE)).await
    }

    /// The note is `album`: keep that, and request it for everyone.
    async fn found(
        &mut self,
        turns: &mut Turns,
        note: &Note,
        lead: &Lead,
        album: &Candidate,
        details: CatalogDetails,
    ) -> Result<(), Halt> {
        if let (Some(id), Some(method)) = (note.deezer_id, lead.mapped) {
            self.resolver()
                .found(DeezerKind::Album, id, album.release_group, method)
                .await?;
        }
        if self
            .ctx
            .db
            .album_note_identified(note, album, self.now)
            .await?
        {
            self.counts.found += 1;
            let note = Note {
                state: NoteState::Found,
                release_group: Some(album.release_group),
                updated_at: self.now,
                ..note.clone()
            };
            self.settle(turns, &note, Some(details)).await?;
        } else {
            // Refused or changed meanwhile; a changed one stays due.
            let next = next_check(note.created_at, self.now);
            self.ctx.db.album_note_checked(note, next).await?;
        }
        Ok(())
    }

    /// Request the album of a found note for everyone who waits for it, one
    /// after the other: what fails for one is tried again for them alone.
    async fn settle(
        &mut self,
        turns: &mut Turns,
        note: &Note,
        details: Option<CatalogDetails>,
    ) -> Result<(), Halt> {
        let db = &self.ctx.db;
        self.counts.checked += 1;
        let Some(group) = note.release_group else {
            db.album_note_lost(note.id, next_check(note.created_at, self.now), self.now)
                .await?;
            return Ok(());
        };
        let Some(ready) = follows::ready(db, Category::Music).await? else {
            tracing::warn!(
                note = note.id,
                "a found album waits: music has no complete source"
            );
            db.album_note_checked(note, self.now + SOON).await?;
            return Ok(());
        };
        let details = match details {
            Some(details) => details,
            None => match self.album(turns, group).await? {
                Ok(details) => details,
                Err(AdapterError::NotFound(_)) => {
                    tracing::warn!(note = note.id, "MusicBrainz no longer has a found album");
                    db.forget_deezer_mbid(DeezerKind::Album, group).await?;
                    db.album_note_lost(note.id, next_check(note.created_at, self.now), self.now)
                        .await?;
                    return Ok(());
                }
                Err(err) => return self.held_up(note, err.code()).await,
            },
        };
        let (artist, album) = match self.record(turns, &details.entry).await? {
            Ok(recorded) => recorded,
            Err(code) => return self.held_up(note, code).await,
        };
        let mut next = TimeDelta::days(1);
        for miss in db.waiting_for_album(note.id).await? {
            match self.request(&miss, &ready.source, &artist, &album).await {
                Ok(()) => {}
                // Somebody else's turn all the same.
                Err(err) => {
                    let code = match err {
                        DbError::RequestOpen | DbError::NoteEnded => None,
                        err => {
                            tracing::error!(note = note.id, member = miss.member_id, error = %err,
                                "a noted album could not be requested");
                            Some("database")
                        }
                    };
                    next = SOON;
                    if let Some(code) = code {
                        self.fail(note, code);
                    }
                }
            }
        }
        db.album_note_checked(note, self.now + next).await?;
        Ok(())
    }

    async fn held_up(&mut self, note: &Note, code: &'static str) -> Result<(), Halt> {
        tracing::warn!(note = note.id, code, "a found album cannot be read");
        self.fail(note, code);
        self.ctx
            .db
            .album_note_checked(note, self.now + SOON)
            .await?;
        Ok(())
    }

    fn fail(&mut self, note: &Note, code: &str) {
        self.counts.failed.push(ReportItem {
            target: format!("note {}", note.id),
            outcome: ItemOutcome::Failed,
            code: Some(code.to_owned()),
            detail: None,
        });
    }

    /// Record the album under the artist it credits first, as a request
    /// from its page does; the code of the reason if that artist cannot be
    /// read.
    async fn record(
        &self,
        turns: &mut Turns,
        album: &CatalogEntry,
    ) -> Result<Result<(CatalogItem, CatalogItem), &'static str>, Halt> {
        let db = &self.ctx.db;
        let Some(artist) = album.album.as_ref().and_then(|facts| facts.artist) else {
            return Ok(Err("no_artist"));
        };
        let provenance = Provenance {
            adapter_type: starr_adapter_musicbrainz::DESCRIPTOR.type_id,
            instance_id: self.instance_id,
            fetched_at: self.now,
            expires_at: self.now + METADATA_TTL,
        };
        let recorded = db
            .resolve_catalog_item(MediaKind::Artist, &[ExternalId::MbArtist(artist)])
            .await?;
        let artist = if let Some(artist) = recorded {
            artist
        } else {
            let title = reference(MediaKind::Artist, artist);
            let mut details = match self.ask(turns, self.mb.artist_alone(&title)).await? {
                Ok(details) => details,
                Err(err) => return Ok(Err(err.code())),
            };
            details.entry.poster.clone_from(&album.poster);
            db.upsert_catalog_item(&details, &provenance, self.now)
                .await?
        };
        let mut albums = db
            .upsert_albums(artist.id, &[album], &provenance, self.now)
            .await?;
        Ok(albums.pop().map(|album| (artist, album)).ok_or("no_album"))
    }

    /// What becomes of the album for one member: nothing while they may not
    /// request music, nothing new if they have asked for it or it is there,
    /// else their request, under their mode and quota.
    async fn request(
        &mut self,
        miss: &Miss,
        source: &SourceTarget,
        artist: &CatalogItem,
        album: &CatalogItem,
    ) -> Result<(), DbError> {
        let db = &self.ctx.db;
        let (note_id, member_id) = (miss.note_id, miss.member_id);
        if miss.member_status != MemberStatus::Active {
            return Ok(());
        }
        let Some(mode) = request_mode(db, member_id).await? else {
            return Ok(());
        };
        let asked = db.asked_for_album(note_id, member_id, album.id).await?;
        if asked.is_some() {
            return db.settle_missed_album(note_id, member_id, asked).await;
        }
        if is_available(db, member_id, artist, album).await? {
            return db.settle_missed_album(note_id, member_id, None).await;
        }
        let created = db
            .create_request(
                &NewRequest {
                    member_id,
                    catalog_item_id: album.parent_id.unwrap_or(artist.id),
                    follow: RequestFollow::Noted { note_id },
                    units: &[Unit {
                        catalog_item_id: album.id,
                        season_number: None,
                    }],
                    mode,
                    source,
                },
                CHECK,
                self.now,
            )
            .await;
        match created {
            Ok(created) => {
                self.counts.requested += 1;
                self.submit |= created.submit;
                Ok(())
            }
            Err(DbError::QuotaUsed) => db.missed_album_over_quota(note_id, member_id, true).await,
            Err(DbError::AlreadyAvailable) => {
                db.settle_missed_album(note_id, member_id, None).await
            }
            Err(err) => Err(err),
        }
    }
}

fn reference(kind: MediaKind, id: Uuid) -> CatalogRef {
    CatalogRef {
        kind,
        id: id.hyphenated().to_string(),
    }
}

/// An album of `MusicBrainz` as it is suggested; `None` for an entry
/// without an MBID.
#[must_use]
pub fn candidate(entry: &CatalogEntry, found_by: FoundBy) -> Option<Candidate> {
    let facts = entry.album.as_ref();
    Some(Candidate {
        release_group: Uuid::parse_str(&entry.item.id).ok()?,
        found_by,
        title: entry.title.clone(),
        artist_name: facts.map_or_default(|f| f.artist_credit.clone()),
        release_type: facts.and_then(|f| f.primary_type),
        released: entry.release_date.map(|date| Released {
            date,
            precision: facts.map_or_default(|f| f.date_precision),
        }),
        refused: false,
    })
}

/// The member's request mode for music, if they may request it.
async fn request_mode(db: &Database, member_id: i64) -> Result<Option<RequestMode>, DbError> {
    Ok(db
        .entitlements(member_id)
        .await?
        .into_iter()
        .find(|e| e.category == Category::Music && e.enabled)
        .map(|e| e.request_mode))
}

async fn is_available(
    db: &Database,
    member_id: i64,
    artist: &CatalogItem,
    album: &CatalogItem,
) -> Result<bool, DbError> {
    let facts = db
        .unit_facts(album.parent_id.unwrap_or(artist.id), member_id)
        .await?;
    let Some(fact) = facts.iter().find(|f| f.catalog_item_id == album.id) else {
        return Ok(false);
    };
    let presence = db
        .album_presence(Category::Music, fact.release_group.as_slice())
        .await?;
    Ok(rules::unit_availability(
        fact.acquisition,
        fact.open_requests,
        presence.unit(None, fact.release_group),
        // As its page says it: some of an album nobody has counted is not
        // all of it.
        Some(rules::album_tracks(fact.expected_episodes)),
    ) == Availability::Available)
}
