//! What admins take back ([`starr_sort::correct`]). It comes before any
//! other work, and no delivery for the album is touched until it is done:
//! the files that delivery would find are not those that stay.

use tokio::time::Instant;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use starr_core::sorting::Holds;
use starr_sort::album::Album;
use starr_sort::choose::Quality;
use starr_sort::{
    Chosen, Corrected, Folders, Problem, Refused, Shelved, Tagger, Uncorrected, Word,
};

use super::client::{
    ChosenEdition, Correction, CorrectionKind, CorrectionReport, EditionTask, Trip,
};
use super::findings::{album_there, count, held, names, other_editions};
use super::{Sorter, TROUBLE, album, pause, today};

/// A word of an admin that is still to be carried out.
#[derive(Debug)]
pub struct Taking {
    task: Task,
    trouble: Option<String>,
    tries: u32,
    not_before: Option<Instant>,
}

#[derive(Debug, Clone)]
struct Task {
    id: Uuid,
    order: i64,
    album: Uuid,
    run: Uuid,
    what: What,
}

#[derive(Debug, Clone)]
enum What {
    Word(Word),
    /// Say which editions the files can be.
    Look,
    Choose(ChosenEdition),
    /// Of a later Starr.
    Unknown,
}

impl Task {
    /// `edition`: needed for anything but a word.
    fn carry_out(
        &self,
        edition: Option<&Known>,
        folders: &Folders,
        tagger: &Tagger,
        still: &dyn Fn() -> bool,
    ) -> Result<Done, Uncorrected> {
        let (task, album, run) = (self.id, self.album, self.run);
        if let What::Word(word) = self.what {
            let correction = starr_sort::Correction {
                task,
                album,
                run,
                word,
            };
            return starr_sort::correct(correction, folders, tagger, today(), still)
                .map(Done::Moved);
        }
        let Some(edition) = edition else {
            return Err(Uncorrected::Refused(Refused::Changed));
        };
        let shelved = Shelved {
            album: &edition.album,
            run,
            quality: edition.quality,
            aside: &edition.aside,
        };
        let What::Choose(chosen) = &self.what else {
            return starr_sort::offers(shelved, folders, tagger, today()).map(Done::Looked);
        };
        let chosen = Chosen {
            task,
            release: chosen.edition,
            plan: &chosen.plan,
        };
        starr_sort::relabel(shelved, chosen, folders, tagger, today(), still).map(Done::Moved)
    }
}

impl What {
    const fn moves(&self) -> bool {
        !matches!(self, Self::Look)
    }
}

impl From<Correction> for Task {
    fn from(correction: Correction) -> Self {
        Self {
            id: correction.id,
            order: correction.order,
            album: correction.release_group,
            run: correction.run,
            what: match correction.kind {
                CorrectionKind::Wrong => What::Word(Word::Wrong),
                CorrectionKind::PutBack => What::Word(Word::PutBack),
                CorrectionKind::Other => What::Unknown,
            },
        }
    }
}

impl From<EditionTask> for Task {
    fn from(task: EditionTask) -> Self {
        Self {
            id: task.id,
            order: task.order,
            album: task.release_group,
            run: task.run,
            what: task.choose.map_or(What::Look, What::Choose),
        }
    }
}

impl Taking {
    /// Whether deliveries for `order` wait for it.
    pub fn is_for(&self, order: i64) -> bool {
        self.task.order == order && self.task.what.moves()
    }

    fn troubled(&mut self, line: String) {
        tracing::warn!(order = self.task.order, "{line}");
        self.trouble = Some(line);
        self.not_before = Some(Instant::now() + pause(TROUBLE, self.tries));
        self.tries += 1;
    }
}

const fn code(refused: Refused) -> &'static str {
    match refused {
        Refused::Changed => "changed",
        Refused::Gone => "gone",
        Refused::NameTaken => "name_taken",
        Refused::OwnFiles => "own_files",
    }
}

impl Sorter {
    /// The list Starr has now: every page names all of them.
    pub(super) fn take_corrections(&mut self, listed: Vec<Correction>, editions: Vec<EditionTask>) {
        let mut before = std::mem::take(&mut self.corrections);
        let editions = editions.into_iter().map(Task::from);
        for task in listed.into_iter().map(Task::from).chain(editions) {
            let known = before.remove(&task.id);
            // A look goes on with the files that are there now.
            let taking = match known {
                Some(taking) => Taking { task, ..taking },
                None => Taking {
                    task,
                    trouble: None,
                    tries: 0,
                    not_before: None,
                },
            };
            self.corrections.insert(taking.task.id, taking);
        }
    }

    pub(super) fn correction_trouble(&self) -> Option<String> {
        let mut all = self.corrections.values();
        all.find_map(|taking| taking.trouble.clone())
    }

    pub(super) fn albums_to_correct(&self) -> impl Iterator<Item = Uuid> {
        self.corrections.values().map(|taking| taking.task.album)
    }

    /// Carries out what is open, one after the other.
    pub(super) async fn correct(&mut self, shutdown: &CancellationToken) -> Result<(), Trip> {
        let ids: Vec<Uuid> = self.corrections.keys().copied().collect();
        for id in ids {
            if shutdown.is_cancelled() {
                break;
            }
            self.correct_one(id, shutdown).await?;
        }
        Ok(())
    }

    async fn correct_one(&mut self, id: Uuid, shutdown: &CancellationToken) -> Result<(), Trip> {
        let Some(taking) = self.corrections.get_mut(&id) else {
            return Ok(());
        };
        if taking.not_before.is_some_and(|at| Instant::now() < at) {
            return Ok(());
        }
        let task = taking.task.clone();
        let edition = match &task.what {
            What::Word(_) => None,
            What::Look | What::Choose(_) => match self.read_album(&task, shutdown).await? {
                Ok(edition) => Some(edition),
                Err(Some(refused)) => return self.say_corrected(&task, &refused).await,
                Err(None) => return Ok(()),
            },
            What::Unknown => {
                taking.troubled(
                    "Starr wants something taken back in a way this sorter does not know: \
                     update it"
                        .to_owned(),
                );
                return Ok(());
            }
        };
        let (folders, tagger) = (self.folders.clone(), self.tagger.clone());
        // Copying can take long. Before the first file moves, Starr says
        // once more that the word still holds.
        let (starr, next) = (self.starr.clone(), self.next.clone());
        let runtime = tokio::runtime::Handle::current();
        let still = move || {
            let page = runtime.block_on(starr.page(next.as_deref()));
            page.is_ok_and(|page| {
                page.corrections.iter().any(|open| open.id == id)
                    || page.other_editions.iter().any(|open| open.id == id)
            })
        };
        let todo = task.clone();
        let moving = tokio::task::spawn_blocking(move || {
            let result = todo.carry_out(edition.as_ref(), &folders, &tagger, &still);
            (result, starr_sort::holds(&folders, todo.album))
        });
        let moved = moving.await;
        let Some(taking) = self.corrections.get_mut(&id) else {
            return Ok(());
        };
        let (result, holds) = match moved {
            Ok(done) => done,
            Err(err) => {
                self.unfinished.may_be = true;
                taking.troubled(format!("Taking back crashed: {err}"));
                return Ok(());
            }
        };
        let holds = holds.map(|holds| held(&holds, false));
        let order = task.order;
        let report = match result {
            Ok(Done::Moved(done)) => {
                // The next list says which files a look at them is about.
                self.corrections
                    .retain(|_, other| other.task.order != order || other.task.what.moves());
                taken_back(order, &done, holds)
            }
            Ok(Done::Looked(offers)) => CorrectionReport {
                editions: Some(other_editions(&offers)),
                state: "done",
                code: None,
                ..CorrectionReport::refused("", holds)
            },
            Err(Uncorrected::Refused(why)) => {
                tracing::info!(order, code = code(why), "not done for an admin");
                CorrectionReport::refused(code(why), holds)
            }
            Err(Uncorrected::Problem(problem)) => {
                if matches!(problem, Problem::Unfinished { .. }) {
                    self.unfinished.may_be = true;
                }
                taking.troubled(line_of(&problem));
                return Ok(());
            }
        };
        self.say_corrected(&task, &report).await
    }

    /// What the files of an album can be, by Starr's catalog, and where more
    /// of them may lie. `Err`: a report that nobody can say, or nothing yet.
    async fn read_album(
        &mut self,
        task: &Task,
        shutdown: &CancellationToken,
    ) -> Result<Result<Known, Option<CorrectionReport>>, Trip> {
        let id = task.id;
        if !self.may_read_details(shutdown).await {
            return Ok(Err(None));
        }
        self.details_at = Some(Instant::now());
        let details = tokio::select! {
            details = self.starr.album_of(id) => details,
            () = shutdown.cancelled() => return Ok(Err(None)),
        };
        let details = match details {
            Ok(details) => details,
            // Somebody said something else since.
            Err(Trip::NotFound) => {
                self.corrections.remove(&id);
                return Ok(Err(None));
            }
            Err(Trip::Refused(why) | Trip::Away(why)) => {
                if let Some(taking) = self.corrections.get_mut(&id) {
                    taking.troubled(format!("Starr cannot say which editions there are: {why}"));
                }
                return Ok(Err(None));
            }
            Err(trip) => return Err(trip),
        };
        let album = match album::album(&details) {
            Some(album) => album,
            // It may be done already, and only the report got lost.
            None if task.what.moves() => Album::unknown(task.album),
            None => return Ok(Err(Some(CorrectionReport::refused("no_editions", None)))),
        };
        let (incoming, order) = (self.incoming.clone(), details.order.id);
        // Without those set aside, the files in place are still something.
        let aside = tokio::task::spawn_blocking(move || incoming.all_of(order)).await;
        Ok(Ok(Known {
            album,
            quality: details.order.quality.into(),
            aside: aside.ok().and_then(Result::ok).unwrap_or_default(),
        }))
    }

    async fn say_corrected(&mut self, task: &Task, report: &CorrectionReport) -> Result<(), Trip> {
        let (id, order) = (task.id, task.order);
        match self.starr.corrected(id, report).await {
            Ok(()) => {
                self.corrections.remove(&id);
                // Files that wait may find another folder now.
                if let Some(open) = self.orders.get_mut(&order) {
                    open.tried = None;
                }
                Ok(())
            }
            Err(Trip::Refused(why)) => {
                if let Some(taking) = self.corrections.get_mut(&id) {
                    taking.troubled(format!("Starr refused what came of taking back: {why}"));
                }
                Ok(())
            }
            // The same answer again, as long as nothing else is done there.
            Err(trip) => Err(trip),
        }
    }
}

struct Known {
    album: Album,
    quality: Quality,
    aside: Vec<String>,
}

enum Done {
    Moved(Corrected),
    Looked(starr_sort::Offers),
}

fn taken_back(order: i64, done: &Corrected, holds: Option<Holds>) -> CorrectionReport {
    tracing::info!(order, folder = ?done.folder, to_bin = done.binned, returned = done.returned, "taken back");
    if !done.kept.is_empty() {
        tracing::warn!(order, kept = ?done.kept, "files changed while they were taken back, and are still there");
    }
    CorrectionReport {
        state: "done",
        code: None,
        returned: count(done.returned),
        kept: names(&done.kept),
        album: done.edition.as_ref().and_then(album_there),
        holds,
        editions: None,
    }
}

fn line_of(problem: &Problem) -> String {
    match problem {
        Problem::Withdrawn => "Starr did not say that files are still to be taken back".to_owned(),
        Problem::DiskFull { free, .. } => format!(
            "Not enough disk space to take files back, {} GB free",
            free >> 30
        ),
        problem => format!("Cannot take back what was sorted: {problem}"),
    }
}
