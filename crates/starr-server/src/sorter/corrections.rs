//! What admins take back ([`starr_sort::correct`]). It comes before any
//! other work, and no delivery for the album is touched until it is done:
//! the files that delivery would find are not those that stay.

use tokio::time::Instant;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use starr_core::sorting::Holds;
use starr_sort::{Corrected, Problem, Refused, Uncorrected, Word};

use super::client::{Correction, CorrectionKind, CorrectionReport, Trip};
use super::findings::{album_there, count, held, names};
use super::{Sorter, TROUBLE, pause, today};

/// A word of an admin that is still to be carried out.
#[derive(Debug)]
pub struct Taking {
    correction: Correction,
    trouble: Option<String>,
    tries: u32,
    not_before: Option<Instant>,
}

impl Taking {
    pub fn is_for(&self, order: i64) -> bool {
        self.correction.order == order
    }

    fn troubled(&mut self, line: String) {
        tracing::warn!(order = self.correction.order, "{line}");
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
    }
}

impl Sorter {
    /// The list Starr has now: every page names all of them.
    pub(super) fn take_corrections(&mut self, listed: Vec<Correction>) {
        let mut before = std::mem::take(&mut self.corrections);
        for correction in listed {
            let known = before.remove(&correction.id);
            let taking = known.unwrap_or(Taking {
                correction,
                trouble: None,
                tries: 0,
                not_before: None,
            });
            self.corrections.insert(taking.correction.id, taking);
        }
    }

    pub(super) fn correction_trouble(&self) -> Option<String> {
        let mut all = self.corrections.values();
        all.find_map(|taking| taking.trouble.clone())
    }

    pub(super) fn albums_to_correct(&self) -> impl Iterator<Item = Uuid> {
        self.corrections
            .values()
            .map(|taking| taking.correction.release_group)
    }

    /// Carries out what is open, one after the other.
    pub(super) async fn correct(&mut self, shutdown: &CancellationToken) -> Result<(), Trip> {
        let ids: Vec<Uuid> = self.corrections.keys().copied().collect();
        for id in ids {
            if shutdown.is_cancelled() {
                break;
            }
            self.correct_one(id).await?;
        }
        Ok(())
    }

    async fn correct_one(&mut self, id: Uuid) -> Result<(), Trip> {
        let Some(taking) = self.corrections.get_mut(&id) else {
            return Ok(());
        };
        if taking.not_before.is_some_and(|at| Instant::now() < at) {
            return Ok(());
        }
        let correction = taking.correction.clone();
        let word = match correction.kind {
            CorrectionKind::Wrong => Word::Wrong,
            CorrectionKind::PutBack => Word::PutBack,
            CorrectionKind::Other => {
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
            page.is_ok_and(|page| page.corrections.iter().any(|open| open.id == id))
        };
        let order = correction.order;
        let moving = tokio::task::spawn_blocking(move || {
            let task = starr_sort::Correction {
                task: id,
                album: correction.release_group,
                run: correction.run,
                word,
            };
            let result = starr_sort::correct(task, &folders, &tagger, today(), &still);
            (result, starr_sort::holds(&folders, task.album))
        });
        let (result, holds) = match moving.await {
            Ok(done) => done,
            Err(err) => {
                self.unfinished.may_be = true;
                taking.troubled(format!("Taking back crashed: {err}"));
                return Ok(());
            }
        };
        let holds = holds.map(|holds| held(&holds, false));
        let report = match result {
            Ok(done) => taken_back(order, &done, holds),
            Err(Uncorrected::Refused(why)) => {
                tracing::info!(order, code = code(why), "not taken back");
                CorrectionReport {
                    state: "refused",
                    code: Some(code(why)),
                    returned: 0,
                    kept: names(&[]),
                    album: None,
                    holds,
                }
            }
            Err(Uncorrected::Problem(problem)) => {
                if matches!(problem, Problem::Unfinished { .. }) {
                    self.unfinished.may_be = true;
                }
                taking.troubled(line_of(&problem));
                return Ok(());
            }
        };
        match self.starr.corrected(id, &report).await {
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
