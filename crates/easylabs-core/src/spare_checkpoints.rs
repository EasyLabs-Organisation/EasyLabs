//! Freeing the space of a finished run: the checkpoints that nothing needs any more go.
//!
//! A run keeps every checkpoint it saved, and each of them holds the whole model. Once the run is
//! finished nobody goes on from the earlier ones, so a person can let them go. These stay:
//!
//! - The last one. It is what the run made, and it proves that the run is finished.
//! - Every one that another run of the project, a group with several seeds or a recipe begins
//!   with, and the one the caller names, whose recipe nobody saved yet.
//! - One that somebody protected against changes.
//! - One that was not among those the caller was told of: a removal takes what a person agreed to,
//!   and nothing that came to it since.
//!
//! What is removed does not come back. So if one of the files that say what something begins with
//! cannot be read and may name the run, all of them stay ([`RunRemovalError::StartUnknown`]).
//!
//! The event log tells the history of the run and stays as it is, so it goes on naming the
//! checkpoints that went. Whoever asks for the checkpoints of a run gets those that are there
//! ([`runs::is_there`]).
//!
//! Each file goes by itself, under the lock of the run. A removal that is ended in between leaves
//! a finished run with some checkpoints fewer, and the next one does the rest.

use crate::{
    Core, CoreError, Left, Project, RunRemovalError, RunState, crash_points,
    elsewhere::Note,
    publish::remove_file,
    run_folder::{self, CHECKPOINTS_FOLDER, run_folder},
    run_removal::{Entry, look_into},
    runs::{self, SaidStart, Unread},
    saved_file::is_missing,
    seed_group,
};
use easylabs_ir::{Event, RetryLimits, StartWeights, read_in_project};
use std::collections::{BTreeMap, BTreeSet};

/// The checkpoints of a run that nothing needs ([`Core::spare_checkpoints`]).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SpareCheckpoints {
    /// The bytes their files hold.
    pub bytes: u64,
    /// Their files, inside the project.
    pub files: Vec<String>,
    /// How many checkpoints the run has in all; 0 if none of them was looked at.
    pub all: u64,
    /// The steps of those that stay besides the last one, rising: another run, a group with
    /// several seeds or a recipe begins with them.
    pub begun_with: Vec<u64>,
}

/// What [`Core::remove_spare_checkpoints`] did.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct CheckpointRemoval {
    /// The bytes the removed files held.
    pub bytes: u64,
    /// The files that stay for now, inside the project: another program has them open, or they
    /// are protected against changes. Usually empty. The next removal tries them again.
    pub left: Vec<String>,
}

/// The checkpoints of a run by what becomes of them.
#[derive(Default)]
struct Sorted {
    /// Those that nothing needs.
    spare: Vec<Entry>,
    /// How many there are in all.
    all: u64,
    /// The steps of those that stay besides the last one.
    begun_with: Vec<u64>,
}

impl Core {
    /// The checkpoints of the finished run `run_id` of `project` that nothing needs: all but the
    /// last one and those that another run, a group with several seeds or a recipe begins with.
    /// `needed` is the step of one more, if there is one: a recipe that somebody has on screen
    /// and has not saved may begin with it, and no file says so. Nothing is changed.
    ///
    /// Of a run that is not finished none is spare, and neither of one whose files may still lie
    /// on another machine.
    ///
    /// # Errors
    ///
    /// Among others [`RunRemovalError::StartUnknown`], if a file cannot be read that may begin
    /// with one of them.
    pub fn spare_checkpoints(
        &self,
        project: &Project,
        run_id: &str,
        needed: Option<u64>,
    ) -> Result<SpareCheckpoints, CoreError> {
        let sorted = self
            .open_project(&project.folder)
            .and_then(|project| self.sort_checkpoints(&project, run_id, needed))
            .map_err(self.within(project))?;
        let sizes = sorted.spare.iter().map(|file| file.bytes);
        Ok(SpareCheckpoints {
            bytes: sizes.fold(0, u64::saturating_add),
            files: sorted.spare.into_iter().map(|file| file.shown).collect(),
            all: sorted.all,
            begun_with: sorted.begun_with,
        })
    }

    /// Removes those of the `files` that are checkpoints of the run `run_id` of `project` which
    /// nothing needs. [`Core::spare_checkpoints`] tells of them, and no other one goes. Before
    /// the first one goes, the last one is read and is the file the event log records. The run
    /// stays finished, whatever happens in between.
    ///
    /// Nothing is removed while something else holds the lock of the run
    /// ([`CoreError::RunBusy`]).
    pub fn remove_spare_checkpoints(
        &self,
        project: &Project,
        run_id: &str,
        files: &[String],
    ) -> Result<CheckpointRemoval, CoreError> {
        let agreed: BTreeSet<&str> = files.iter().map(String::as_str).collect();
        self.writable(project)
            .and_then(|(project, _)| {
                run_folder::existing(&project.folder, run_id, &project.limits)?;
                let _lock = run_folder::lock(&project.folder, run_id, &project.limits)?;
                let mut spare = self.sort_checkpoints(&project, run_id, None)?.spare;
                spare.retain(|file| agreed.contains(file.shown.as_str()));
                Ok(remove(&spare))
            })
            .map_err(self.within(project))
    }

    fn sort_checkpoints(
        &self,
        project: &Project,
        run_id: &str,
        needed: Option<u64>,
    ) -> Result<Sorted, CoreError> {
        let (root, limits) = (&project.folder, &project.limits);
        let folder = run_folder(run_id);
        let mut recorded = BTreeMap::new();
        let assessed = runs::assess(root, run_id, limits, &mut |event| {
            if let Event::Checkpoint { step, file, .. } = event {
                recorded.insert(format!("{folder}/{file}"), *step);
            }
        })?;
        let note = Note::glance(root, run_id, limits)?;
        let is_here = note.is_none_or(|note| note.left == Left::Nothing);
        let is_done = assessed.state == RunState::Finished;
        let Some(last) = assessed.log.last_checkpoint.filter(|_| is_done && is_here) else {
            return Ok(Sorted::default());
        };
        let mut begun_with = self.steps_begun_with(project, run_id)?;
        begun_with.extend(needed);
        let place = format!("{folder}/{CHECKPOINTS_FOLDER}/");
        let path = run_folder::existing(root, run_id, limits)?;
        let contents = look_into(&path, &folder)?;
        let mut sorted = Sorted::default();
        let mut has_last = false;
        for file in contents.files {
            let name = file.path.file_name().and_then(|name| name.to_str());
            let is_checkpoint = name.and_then(runs::named_step).is_some();
            if !(is_checkpoint && file.shown.starts_with(&place)) {
                continue;
            }
            sorted.all += 1;
            match recorded.get(&file.shown) {
                Some(step) if *step == last.step => has_last = true,
                Some(step) if begun_with.contains(step) => sorted.begun_with.push(*step),
                _ if contents.protected.contains(&file.shown) => {}
                _ => sorted.spare.push(file),
            }
        }
        sorted.begun_with.sort_unstable();
        // It was read a moment ago. If it cannot be told from the others now, all of them stay.
        Ok(if has_last { sorted } else { Sorted::default() })
    }

    /// The steps of the run `run_id` of `project` that another run, a group with several seeds or
    /// a recipe begins with. What names the run without a step begins with its last checkpoint.
    /// Fails with the first file that cannot be read and may name the run.
    fn steps_begun_with(
        &self,
        project: &Project,
        run_id: &str,
    ) -> Result<BTreeSet<u64>, CoreError> {
        let mut starts = seed_group::said_starts(project)?;
        for other in runs::run_names(&project.folder, &project.limits)? {
            starts.push(runs::said_start(&project.folder, &other, &project.limits));
        }
        let recipes = project.recipes.iter();
        starts.extend(recipes.map(|file| self.start_of_recipe(project, file)));
        let mut steps = BTreeSet::new();
        for start in starts {
            match start {
                Ok(Some(StartWeights::Run { run, step })) if run == run_id => steps.extend(step),
                Ok(_) => {}
                Err(unread) => {
                    let mut unread = unread.into_iter();
                    if let Some(doubt) = unread.find(|it| may_name(project, &it.file, run_id)) {
                        return Err(RunRemovalError::StartUnknown {
                            run: run_id.to_owned(),
                            file: doubt.file,
                            reason: doubt.reason,
                        }
                        .into());
                    }
                }
            }
        }
        Ok(steps)
    }

    /// What the recipe in the file `file` of `project` begins with.
    fn start_of_recipe(&self, project: &Project, file: &str) -> SaidStart {
        match self.load_recipe(project, file) {
            Ok(recipe) => Ok(recipe.start),
            // Somebody deleted it a moment ago.
            Err(_) if is_missing(&project.folder, file, &project.limits).unwrap_or(false) => {
                Ok(None)
            }
            Err(error) => Err(vec![Unread {
                file: file.to_owned(),
                reason: error.to_string(),
            }]),
        }
    }
}

/// Whether the file `file` of `project`, which cannot be read as what it should be, may name the
/// run `run_id`: its text may, or nobody can read that either.
fn may_name(project: &Project, file: &str, run_id: &str) -> bool {
    let limits = &project.limits;
    let max_bytes = limits.files.max_file_bytes;
    let bytes = read_in_project(
        &project.folder,
        file,
        limits.graph.max_text_bytes,
        max_bytes,
    );
    let Ok(bytes) = bytes else {
        return true;
    };
    may_name_in(&bytes, run_id)
}

/// Whether `text` may name the run `run_id`. A longer name with this one in it is that of another
/// run: the second run of a second is called like the first with a number behind it. A text that
/// ends in the middle of the name may be torn there.
fn may_name_in(text: &[u8], run_id: &str) -> bool {
    let name = run_id.as_bytes();
    let is_of_a_name =
        |byte: &u8| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-' | b'.');
    (0..text.len()).any(|at| {
        let (before, rest) = text.split_at(at);
        if before.last().is_some_and(is_of_a_name) {
            return false;
        }
        match rest.strip_prefix(name) {
            Some(behind) => !behind.first().is_some_and(is_of_a_name),
            None => name.starts_with(rest),
        }
    })
}

/// Removes `files`, one after the other. One that stays keeps none of the others.
fn remove(files: &[Entry]) -> CheckpointRemoval {
    let mut removal = CheckpointRemoval::default();
    let mut patience = RetryLimits::default();
    for file in files {
        crash_points::reached("removing a checkpoint nothing needs", || {});
        if remove_file(&file.path, &patience).is_ok() {
            removal.bytes = removal.bytes.saturating_add(file.bytes);
        } else {
            removal.left.push(file.shown.clone());
            // Whatever holds one file often holds others, and nobody waits for each.
            patience = RetryLimits::NONE;
        }
    }
    removal
}

#[cfg(test)]
mod tests {
    use super::may_name_in;

    #[test]
    fn a_text_names_a_run_by_its_whole_name_or_ends_in_it() {
        let run = "run-20261225-140120";
        for text in [
            r#"{"start":{"run":"run-20261225-140120","step":20"#,
            "runs/run-20261225-140120/checkpoints/part1",
            "run-20261225-140120",
            r#"{"start":{"run":"run-20261225-14"#,
            r#"{"run_id":"run-20261225-140120-2","start":{"run":"run-20261225-140120""#,
        ] {
            assert!(may_name_in(text.as_bytes(), run), "{text}");
        }
        for text in [
            r#"{"run_id":"run-20261225-140120-2","seed":1"#,
            r#"{"run_id":"run-20261225-140121","seed":1"#,
            r#"{"run_id":"old-run-20261225-140120","seed":1"#,
            r#"{"optimizer"#,
            "{",
            "",
        ] {
            assert!(!may_name_in(text.as_bytes(), run), "{text}");
        }
    }
}
