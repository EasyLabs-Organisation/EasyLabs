//! Removing a run from a project, and what in the project has to do with it.
//!
//! # One step
//!
//! The files of a run are many and can be large, so a removal can be ended between two of them.
//! One step decides: the folder `runs/<run_id>/` gets the name `runs/.removed-<n>-<run_id>/`, which
//! no reader takes for a run, because the name of a run begins with a letter. Ended before that
//! step, the run is whole; ended after it, the run is gone. There is no moment at which half a run
//! passes for one. What is left to do then follows from the name of the folder alone, so the next
//! removal or the next time somebody opens the project does it
//! ([`Core::finish_run_removals`]): the groups the run belonged to forget it, its files go, and
//! the folder goes last.
//!
//! # Only what a run has
//!
//! `docs/file-formats.md` lists the files of a run, and [`Place`] knows their names. Anything
//! else in the folder may be work of a person: then nothing at all is removed, and the refusal
//! names it. A link of any kind is such a thing; none is followed. So is a file or a folder that
//! is protected against changes. The only files of others that go with a run are those the
//! system puts into every folder somebody looks into ([`is_of_the_system`]).
//!
//! # Not while it is used
//!
//! A run that computes, here, in another program or on another machine, is not removed, and
//! neither is one that somebody reads under its lock. Windows gives no folder another name while
//! a file in it is open, so a run another program looks into stays whole there; elsewhere that
//! program goes on reading what it has open.
//!
//! # What stays
//!
//! The data, the graphs and the recipes of the project stay as they are, and so does every other
//! run. Some of them can need the run that goes, or are built on it: [`Core::run_use`] says which,
//! so that a person decides knowing it.

use crate::{
    Core, CoreError, Left, Project, RunState, crash_points,
    elsewhere::{EXCHANGE_FOLDER, Note},
    publish::remove_file,
    run_folder::{
        self, CHECKPOINTS_FOLDER, FILES_FOLDER, RUNS_FOLDER, STAGING_FOLDER, file_name, run_folder,
    },
    runs, seed_group,
    text::shown,
};
use easylabs_ir::{
    HeldLock, RetryLimits, RunFileKind, StartWeights, TEMPORARY_SUFFIX, WriteError,
    check_file_identifier, check_identifier, is_link, is_missing, is_temporary_of, look_at_listed,
    nothing_at, printable, rename_folder, resolve_in_project,
};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::{self, ErrorKind},
    iter,
    path::{Path, PathBuf},
    thread,
    time::Instant,
};

/// How the name of the folder of a removed run begins; a number, `-` and the name of the run
/// follow.
const HIDDEN_PREFIX: &str = ".removed-";
/// How many names for the folder of one removed run are tried.
const NAME_TRIES: u32 = 1000;
/// No file system has longer names.
const MOST_NAME_BYTES: usize = 255;

/// Why a run was not removed. Each kind has a stable code.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum RunRemovalError {
    /// Something in the folder of the run is none of the files of a run.
    #[error(
        "\"{file}\" lies in the folder of the run \"{run}\" and does not belong to a run, so \
         nothing was removed"
    )]
    Foreign {
        /// The name of the run.
        run: String,
        /// The file, the folder or the link, inside the project.
        file: String,
    },
    /// Something of the run is protected against changes.
    #[error("\"{file}\" of the run \"{run}\" is protected against changes, so nothing was removed")]
    Protected {
        /// The name of the run.
        run: String,
        /// The file or the folder, inside the project.
        file: String,
    },
    /// Another program has something of the run open.
    #[error(
        "another program has \"{file}\" of the run \"{run}\" open, so nothing was removed: \
         {reason}"
    )]
    HeldOpen {
        /// The name of the run.
        run: String,
        /// The file or the folder inside the project; the folder of the run if the system does
        /// not say which one it is.
        file: String,
        /// What the operating system reported.
        reason: String,
    },
    /// The run may still compute on another machine.
    #[error(
        "the run \"{run}\" may still compute on \"{machine}\", so nothing was removed; connect \
         to it, or give it up there"
    )]
    MayCompute {
        /// The name of the run.
        run: String,
        /// The name of the machine.
        machine: String,
    },
    /// A file that says what something begins with cannot be read, and may name a checkpoint of
    /// the run.
    #[error(
        "\"{file}\" cannot be read and may begin with a checkpoint of the run \"{run}\", so none \
         was removed: {reason}"
    )]
    StartUnknown {
        /// The name of the run.
        run: String,
        /// The file, inside the project: of another run, of a group with several seeds, or a
        /// recipe.
        file: String,
        /// Why it cannot be read.
        reason: String,
    },
}

impl RunRemovalError {
    /// The stable code of this kind of error.
    pub fn code(&self) -> &'static str {
        match self {
            Self::Foreign { .. } => "EL-CORE-193",
            Self::Protected { .. } => "EL-CORE-194",
            Self::HeldOpen { .. } => "EL-CORE-195",
            Self::MayCompute { .. } => "EL-CORE-196",
            Self::StartUnknown { .. } => "EL-CORE-197",
        }
    }

    /// Every text of the error that may hold a path.
    pub(crate) fn texts_mut(&mut self) -> Vec<&mut String> {
        match self {
            Self::Foreign { run, file } | Self::Protected { run, file } => vec![run, file],
            Self::HeldOpen { run, file, reason } | Self::StartUnknown { run, file, reason } => {
                vec![run, file, reason]
            }
            Self::MayCompute { run, machine } => vec![run, machine],
        }
    }
}

/// What in a project has to do with runs that somebody wants to remove ([`Core::run_use`]).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct RunUse {
    /// The bytes the files of the runs hold.
    pub bytes: u64,
    /// The other runs that are not done and need one of the runs to go on, oldest first, and then
    /// the groups in which a run that begins with one of them is still to be made.
    pub needed_by: Vec<String>,
    /// The other runs that began with the weights of one of the runs, also over runs in between,
    /// and need nothing of it any more, oldest first. They stay as they are, but nobody can tell
    /// afterwards what they learned from first
    /// ([`EvaluationReport::start_unknown`](crate::EvaluationReport::start_unknown)).
    pub built_on_by: Vec<String>,
    /// The recipe files that begin with one of the runs, `recipes/<name>.json`.
    pub recipes: Vec<String>,
    /// The groups with several seeds that one of the runs belongs to. Its seed then counts as one
    /// that was not computed yet.
    pub groups: Vec<String>,
    /// The machines on which files of the runs may still lie, by the names the user gave them.
    /// Those files stay there.
    pub machines: Vec<String>,
}

/// What [`Core::remove_run`] did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunRemoval {
    /// The bytes the removed files held.
    pub bytes: u64,
    /// What stays for now although the run is gone, inside the project: files another program
    /// took hold of or put there at that moment. Usually empty. The next removal tries again, and
    /// so does [`Core::finish_run_removals`].
    pub left: Vec<String>,
    /// What had to do with the run, as [`Core::run_use`] told it right before.
    pub used: RunUse,
}

impl Core {
    /// What in `project` has to do with the runs `run_ids`: what a person has to know before they
    /// remove them. One that is removed together with another needs nothing of it any more.
    /// Nothing is changed.
    ///
    /// If one of them cannot be removed, the answer is the error [`Core::remove_run`] would give.
    /// Many runs take their time: once `cancelled` says so, the call ends with what it has found.
    pub fn run_use(
        &self,
        project: &Project,
        run_ids: &[String],
        cancelled: &dyn Fn() -> bool,
    ) -> Result<RunUse, CoreError> {
        self.open_project(&project.folder)
            .and_then(|project| {
                let chosen = run_ids.iter().map(String::as_str).collect();
                self.use_of(&project, &chosen, cancelled)
            })
            .map_err(self.within(project))
    }

    /// Removes the run `run_id` of `project` with its model, its events and everything else in
    /// its folder. The data, the graphs, the recipes and every other run stay.
    ///
    /// Nothing is removed while the run is used ([`CoreError::RunBusy`],
    /// [`RunRemovalError::MayCompute`]), and neither if anything in its folder is not of a run, is
    /// protected against changes or, on Windows, open in another program ([`RunRemovalError`]).
    /// `run_id` has to be the name of the run as it is written; any other is
    /// [`CoreError::UnknownRun`]. A removal that is ended in between leaves the run whole, or
    /// gone with a rest that [`Core::finish_run_removals`] clears away.
    ///
    /// The groups with several seeds the run belonged to stay readable: its seed counts as one
    /// that was not computed yet, and a group none of whose runs is there any more goes as well.
    pub fn remove_run(&self, project: &Project, run_id: &str) -> Result<RunRemoval, CoreError> {
        self.writable(project)
            .and_then(|(project, _)| {
                self.remove_in(&project, run_id).map_err(|error| {
                    // Another program removed it while this one looked at it.
                    if is_gone(&project, run_id) {
                        unknown(run_id)
                    } else {
                        error
                    }
                })
            })
            .map_err(self.within(project))
    }

    /// Clears away what removals of runs that were ended in between left in `project`. The runs
    /// are gone already; what still cannot go stays for the next time. A folder open for reading
    /// only is refused.
    pub fn finish_run_removals(&self, project: &Project) -> Result<(), CoreError> {
        self.writable(project)
            .and_then(|(project, _)| finish_all(&project))
            .map_err(self.within(project))
    }

    fn remove_in(&self, project: &Project, run_id: &str) -> Result<RunRemoval, CoreError> {
        // Whatever keeps an earlier rest does not keep this run.
        let _ = finish_all(project);
        let used = self.use_of(project, &BTreeSet::from([run_id]), &crate::service::never)?;
        let (hidden, _lock) = hide(project, run_id)?;
        let finished = finish(project, &hidden, RetryLimits::default());
        Ok(RunRemoval {
            bytes: finished.bytes,
            left: finished.left,
            used,
        })
    }

    /// What has to do with the runs `chosen` of `project`, or why one of them cannot be removed.
    fn use_of(
        &self,
        project: &Project,
        chosen: &BTreeSet<&str>,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<RunUse, CoreError> {
        let mut used = RunUse::default();
        for run_id in chosen {
            if cancelled() {
                return Ok(used);
            }
            // Before anything else, since the files of a run that computes change all the time.
            run_folder::existing(&project.folder, run_id, &project.limits)?;
            if run_folder::in_use(&project.folder, run_id, &project.limits)? {
                return Err(CoreError::RunBusy {
                    run: (*run_id).to_owned(),
                });
            }
            let note = Note::glance(&project.folder, run_id, &project.limits)?;
            let run = removable(project, run_id, note)?;
            used.bytes = used.bytes.saturating_add(run.contents.bytes());
            if let Some(machine) = run.machine
                && !used.machines.contains(&machine)
            {
                used.machines.push(machine);
            }
        }
        // The run each of the others began with. Most began with random numbers, and their files
        // need no closer look.
        let mut begun = BTreeMap::new();
        for run_id in runs::run_names(&project.folder, &project.limits)? {
            if cancelled() {
                return Ok(used);
            }
            if chosen.contains(run_id.as_str()) {
                continue;
            }
            let start = runs::named_start(&project.folder, &run_id, &project.limits);
            if let Some(StartWeights::Run { run, .. }) = start {
                begun.insert(run_id, run);
            }
        }
        for (run_id, first) in &begun {
            if cancelled() {
                return Ok(used);
            }
            if !leads_to_one_of(first, &begun, chosen) {
                continue;
            }
            match self.needs_its_start(project, run_id) {
                None => {}
                Some(true) if chosen.contains(first.as_str()) => {
                    used.needed_by.push(run_id.clone());
                }
                Some(_) => used.built_on_by.push(run_id.clone()),
            }
        }
        for group in seed_group::groups_at_a_glance(project)? {
            let going = |run: &String| chosen.contains(run.as_str());
            let loses_one = group.runs.iter().any(going);
            // A group that loses every run it has goes with them, and nobody waits for it.
            let goes = loses_one && group.runs.iter().all(going);
            if loses_one && group.seeds > 1 {
                used.groups.push(group.group_id.clone());
            }
            if group.waiting && !goes && begins_with_one_of(group.start.as_ref(), chosen) {
                used.needed_by.push(group.group_id);
            }
        }
        for file in &project.recipes {
            if cancelled() {
                return Ok(used);
            }
            // A recipe that cannot be read trains nothing.
            let recipe = self.load_recipe(project, file);
            if recipe.is_ok_and(|recipe| begins_with_one_of(recipe.start.as_ref(), chosen)) {
                used.recipes.push(file.clone());
            }
        }
        Ok(used)
    }

    /// Whether the run `run_id` of `project`, which began with the weights of another run, is not
    /// done and needs them to go on; none if it is damaged, since nothing goes on from there.
    fn needs_its_start(&self, project: &Project, run_id: &str) -> Option<bool> {
        let hardware = &self.config().hardware;
        match runs::detail(project, run_id, hardware) {
            Ok(detail) => match detail.summary.state {
                RunState::Damaged => None,
                RunState::Finished => Some(false),
                // The rule of `prepare_resume`: a run with a checkpoint of its own holds every
                // number it needs, unless it trains the whole model on preference pairs.
                RunState::Running
                | RunState::Interrupted
                | RunState::Failed
                | RunState::Cancelled => Some(
                    detail.summary.checkpoint_step.is_none()
                        || (detail.recipe.preference.is_some() && detail.recipe.adapter.is_none()),
                ),
            },
            // Without its record: one that is just being made, or that did not begin yet on the
            // machine it was sent to.
            Err(_) => runs::summary(project, run_id, hardware)
                .filter(|summary| summary.state != RunState::Damaged)
                .map(|_| true),
        }
    }
}

/// Whether `first`, the run another one began with, is one of the runs `chosen` or was built on
/// one of them, as `begun` says of every run which one it began with.
fn leads_to_one_of(first: &str, begun: &BTreeMap<String, String>, chosen: &BTreeSet<&str>) -> bool {
    let way = iter::successors(Some(first), |run| begun.get(*run).map(String::as_str));
    // Files that name each other lead round in circles.
    way.take(begun.len() + 1).any(|run| chosen.contains(run))
}

/// Whether `start` names one of the runs `chosen`.
fn begins_with_one_of(start: Option<&StartWeights>, chosen: &BTreeSet<&str>) -> bool {
    matches!(start, Some(StartWeights::Run { run, .. }) if chosen.contains(run.as_str()))
}

fn unknown(run_id: &str) -> CoreError {
    CoreError::UnknownRun {
        run: run_id.to_owned(),
    }
}

/// Whether `project` has no folder for the run `run_id`.
fn is_gone(project: &Project, run_id: &str) -> bool {
    matches!(
        run_folder::existing(&project.folder, run_id, &project.limits),
        Err(CoreError::UnknownRun { .. })
    )
}

/// A run that can be removed.
struct Removable {
    folder: PathBuf,
    contents: Contents,
    /// The machine on which files of it may still lie.
    machine: Option<String>,
}

/// The run `run_id` of `project`, whose note about another machine is `note`, if nothing keeps it
/// from being removed. Whether it is in use is left to the caller.
fn removable(project: &Project, run_id: &str, note: Option<Note>) -> Result<Removable, CoreError> {
    let folder = run_folder::existing(&project.folder, run_id, &project.limits)?;
    if !is_written_so(&folder, run_id)? {
        return Err(unknown(run_id));
    }
    let run = || run_id.to_owned();
    let machine = match note.map(|note| (note.left, shown(&note.machine))) {
        None | Some((Left::Nothing, _)) => None,
        Some((Left::Files, machine)) => Some(machine),
        Some((Left::Run, machine)) => {
            return Err(RunRemovalError::MayCompute {
                run: run(),
                machine,
            }
            .into());
        }
    };
    let contents = look_into(&folder, &run_folder(run_id))?;
    if let Some(file) = contents.foreign.first().cloned() {
        return Err(RunRemovalError::Foreign { run: run(), file }.into());
    }
    if let Some(file) = contents.protected.first().cloned() {
        return Err(RunRemovalError::Protected { run: run(), file }.into());
    }
    Ok(Removable {
        folder,
        contents,
        machine,
    })
}

/// Whether the folder `folder` has the name `run_id` letter by letter. Windows and macOS find it
/// under a name with other capital letters as well, by which no group and no recipe names it.
fn is_written_so(folder: &Path, run_id: &str) -> Result<bool, CoreError> {
    let runs = folder.parent().unwrap_or(folder);
    let failed = |error: io::Error| CoreError::io("reading the folder", runs, &error);
    for entry in fs::read_dir(runs).map_err(failed)? {
        if entry.map_err(failed)?.file_name() == run_id {
            return Ok(true);
        }
    }
    Ok(false)
}

/// A place in the folder of a run: the folder itself or one of those in it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Place {
    /// `runs/<run_id>/`
    Run,
    /// `blocks/`
    Blocks,
    /// `checkpoints/`
    Checkpoints,
    /// `checkpoints/part<k>/`
    CheckpointsOfPart,
    /// `files/`
    Files,
    /// `files/part<k>/`
    FilesOfPart,
    /// `remote/`
    Exchange,
    /// `staging/`
    Staging,
}

impl Place {
    /// The place that the folder `name` in this one is, if a run has such a folder.
    fn folder(self, name: &str) -> Option<Self> {
        let of_a_part = runs::part_number(name).is_some();
        match self {
            Self::Run => match name {
                "blocks" => Some(Self::Blocks),
                CHECKPOINTS_FOLDER => Some(Self::Checkpoints),
                FILES_FOLDER => Some(Self::Files),
                EXCHANGE_FOLDER => Some(Self::Exchange),
                STAGING_FOLDER => Some(Self::Staging),
                _ => None,
            },
            Self::Checkpoints => of_a_part.then_some(Self::CheckpointsOfPart),
            Self::Files => of_a_part.then_some(Self::FilesOfPart),
            _ => None,
        }
    }

    /// Whether the file `name` in this place goes with the run: one of its own files, what a write
    /// of one left, or what the system put there.
    fn holds(self, name: &str) -> bool {
        let known = |name: &str| self.has(name);
        known(name)
            || is_temporary_of_one(name, known)
            || is_of_the_system(name)
            || name.strip_prefix("._").is_some_and(known)
    }

    /// Whether a run has a file `name` here.
    fn has(self, name: &str) -> bool {
        match self {
            Self::Run => {
                matches!(
                    name,
                    "run.lock"
                        | "recipe.json"
                        | "graph.json"
                        | "dataset.json"
                        | "manifest.json"
                        | "events.jsonl"
                        | "remote.json"
                ) || is_numbered(name, "events.torn-", ".jsonl")
                    || is_numbered(name, "remote.unreadable-", ".json")
            }
            Self::Blocks => [".toml", ".block.json", ".formula", ".rhai"]
                .iter()
                .filter_map(|end| name.strip_suffix(end))
                .any(|id| check_identifier(id, MOST_NAME_BYTES).is_ok()),
            Self::Checkpoints | Self::Files => false,
            Self::CheckpointsOfPart => runs::named_step(name).is_some(),
            Self::FilesOfPart => [RunFileKind::Adapter, RunFileKind::PreferenceReference]
                .into_iter()
                .any(|kind| name == file_name(kind)),
            Self::Exchange => is_of_the_exchange(name),
            Self::Staging => is_staged(name),
        }
    }
}

/// Whether `name` is `<before><n><after>` with a number written in digits.
fn is_numbered(name: &str, before: &str, after: &str) -> bool {
    let digits = name
        .strip_prefix(before)
        .and_then(|rest| rest.strip_suffix(after));
    digits.is_some_and(|digits| {
        !digits.is_empty() && digits.bytes().all(|byte| byte.is_ascii_digit())
    })
}

/// Whether `name` is one of the files the core exchanges with a machine for a segment.
fn is_of_the_exchange(name: &str) -> bool {
    let Some((part, rest)) = name.split_once('.') else {
        return false;
    };
    runs::part_number(part).is_some()
        && (matches!(
            rest,
            "order.json" | "jsonl" | "damaged.jsonl" | "engine.json"
        ) || is_numbered(rest, "whole-", ".jsonl"))
}

/// Whether `name` is what a worker or a download leaves in the staging folder: the name of a
/// checkpoint or of another file of a segment, with whatever it adds while it writes. The next
/// segment removes such a file as well.
fn is_staged(name: &str) -> bool {
    let name = name.trim_start_matches('.');
    let of_a_step = name
        .strip_prefix("step")
        .is_some_and(|rest| rest.starts_with(|character: char| character.is_ascii_digit()));
    of_a_step
        || [
            RunFileKind::Adapter,
            RunFileKind::PreferenceReference,
            RunFileKind::MergedWeights,
        ]
        .into_iter()
        .any(|kind| name.starts_with(file_name(kind)))
}

/// Whether `name` is the temporary file of a write of a file `known` says yes to:
/// `.<file>.<digits>.<digits>.tmp`. One that may be the only name of its content, which a write
/// marks as kept, is none: whether that goes is for a person to decide.
fn is_temporary_of_one(name: &str, known: impl Fn(&str) -> bool) -> bool {
    let target = || {
        let rest = name.strip_prefix('.')?.strip_suffix(TEMPORARY_SUFFIX)?;
        let (rest, _) = rest.rsplit_once('.')?;
        Some(rest.rsplit_once('.')?.0)
    };
    target().is_some_and(|file| known(file) && is_temporary_of(name.as_ref(), file.as_ref()))
}

/// Whether the system puts a file `name` into a folder somebody looks into. It holds how the
/// folder looks there and nothing else, and hardly anybody sees it, so it keeps no run. The other
/// one macOS makes, `._<file>` beside a file on a drive without room for its extra data, goes with
/// that file.
fn is_of_the_system(name: &str) -> bool {
    matches!(name, ".DS_Store" | "Thumbs.db" | "desktop.ini")
}

/// What lies in the folder of a run.
#[derive(Default)]
pub(crate) struct Contents {
    /// The files that go with the run.
    pub(crate) files: Vec<Entry>,
    /// The folders of the run, each after the one it lies in.
    folders: Vec<Entry>,
    /// What does not belong to a run, by its path inside the project, sorted.
    foreign: Vec<String>,
    /// What is protected against changes, by its path inside the project, sorted.
    pub(crate) protected: Vec<String>,
}

/// A file or a folder of a run.
pub(crate) struct Entry {
    pub(crate) path: PathBuf,
    /// Its path inside the project.
    pub(crate) shown: String,
    /// The bytes of a file; 0 for a folder.
    pub(crate) bytes: u64,
}

impl Contents {
    fn bytes(&self) -> u64 {
        let sizes = self.files.iter().map(|file| file.bytes);
        sizes.fold(0, u64::saturating_add)
    }
}

/// Looks at everything in `folder`, the folder of a run, whose path inside the project is `shown`.
/// Nothing is changed and no link is followed. What goes while it is looked at is not there.
pub(crate) fn look_into(folder: &Path, shown: &str) -> Result<Contents, CoreError> {
    let mut contents = Contents::default();
    let found = fs::symlink_metadata(folder)
        .map_err(|error| CoreError::io("reading the folder", folder, &error))?;
    if is_protected(&found) {
        contents.protected.push(shown.to_owned());
    }
    let mut open = vec![(folder.to_owned(), shown.to_owned(), Place::Run)];
    while let Some((folder, shown, place)) = open.pop() {
        let failed = |error: io::Error| CoreError::io("reading the folder", &folder, &error);
        let entries = match fs::read_dir(&folder) {
            Err(error) if place != Place::Run && nothing_at(&folder, &error) => continue,
            entries => entries.map_err(failed)?,
        };
        for entry in entries {
            let entry = entry.map_err(failed)?;
            let (path, name) = (entry.path(), entry.file_name());
            let found = look_at_listed(&path)
                .map_err(|error| CoreError::io("looking at", &path, &error))?;
            // Another program may remove files of the run at this moment.
            let Some(found) = found else {
                continue;
            };
            let entry = Entry {
                path,
                shown: format!("{shown}/{}", printable(&name.to_string_lossy())),
                bytes: if found.is_file() { found.len() } else { 0 },
            };
            // EasyLabs gives no name that is not text.
            let name = name.to_str().filter(|_| !is_link(&found)).unwrap_or("");
            let inner = place.folder(name).filter(|_| found.is_dir());
            if inner.is_none() && !(found.is_file() && place.holds(name)) {
                contents.foreign.push(entry.shown);
                continue;
            }
            if is_protected(&found) {
                contents.protected.push(entry.shown.clone());
            }
            match inner {
                Some(inner) => {
                    open.push((entry.path.clone(), entry.shown.clone(), inner));
                    contents.folders.push(entry);
                }
                None => contents.files.push(entry),
            }
        }
    }
    contents.foreign.sort();
    contents.protected.sort();
    Ok(contents)
}

/// Whether what `found` describes is protected against changes. Windows marks a folder in the
/// same way for its look alone, which protects nothing in it.
fn is_protected(found: &fs::Metadata) -> bool {
    found.permissions().readonly() && !(cfg!(windows) && found.is_dir())
}

/// The folder of a removed run, for as long as it is still there.
struct Hidden {
    path: PathBuf,
    /// Its path inside the project.
    shown: String,
    /// The run it was.
    run_id: String,
}

impl Hidden {
    /// The `number`th folder of a removed run `run_id` in the folder `runs`.
    fn new(runs: &Path, number: u32, run_id: &str) -> Self {
        let name = format!("{HIDDEN_PREFIX}{number}-{run_id}");
        Self {
            path: runs.join(&name),
            shown: format!("{RUNS_FOLDER}/{name}"),
            run_id: run_id.to_owned(),
        }
    }

    /// The folder `name` in the folder `runs`, if it has the name of one of a removed run.
    fn named(runs: &Path, name: &str) -> Option<Self> {
        let (number, run_id) = name.strip_prefix(HIDDEN_PREFIX)?.split_once('-')?;
        let digits = number.bytes().all(|byte| byte.is_ascii_digit());
        check_file_identifier(run_id, MOST_NAME_BYTES).ok()?;
        let number = number.parse().ok().filter(|_| digits)?;
        Some(Self::new(runs, number, run_id)).filter(|hidden| hidden.path == runs.join(name))
    }
}

/// Gives the folder of the run `run_id` a name no reader takes for a run: the step that removes
/// it. The lock that keeps every job away from the run comes back if it still holds.
fn hide(project: &Project, run_id: &str) -> Result<(Hidden, Option<HeldLock>), CoreError> {
    let runs = resolve_in_project(
        &project.folder,
        RUNS_FOLDER,
        project.limits.graph.max_text_bytes,
    )?;
    let patience = RetryLimits::default();
    let started = Instant::now();
    let mut pause = patience.first_pause;
    let mut lock = None;
    loop {
        let held = match lock.take() {
            Some(held) => held,
            None => run_folder::lock(&project.folder, run_id, &project.limits)?,
        };
        // Asked under the lock and before every attempt: without the lock another program can go
        // on with the run or send it away.
        let note = Note::read(&project.folder, run_id, &project.limits)?;
        let run = removable(project, run_id, note)?;
        let hidden = (1..=NAME_TRIES)
            .map(|number| Hidden::new(&runs, number, run_id))
            .find(|hidden| is_missing(&hidden.path))
            .ok_or_else(|| CoreError::Io {
                operation: "finding a free name for a removed run in",
                path: runs.display().to_string(),
                detail: "every name tried is taken".to_owned(),
            })?;
        // Windows gives no folder another name while a file in it is open, not even this lock. A
        // job that takes it in this moment has it open, so the folder keeps its name.
        lock = (!cfg!(windows)).then_some(held);
        crash_points::reached(
            "giving the folder of a run the name of a removed one",
            || {},
        );
        let Err(error) = rename_folder(&run.folder, &hidden.path, &RetryLimits::NONE) else {
            return Ok((hidden, lock));
        };
        // A step can take effect and report an error all the same.
        if is_missing(&run.folder) && hidden.path.is_dir() {
            return Ok((hidden, lock));
        }
        let may_pass = matches!(error, WriteError::Exists { .. }) || is_held_up(&error);
        if !may_pass || started.elapsed() >= patience.total {
            return Err(not_hidden(run_id, &run, error));
        }
        thread::sleep(pause);
        pause = pause.saturating_mul(2).min(patience.longest_pause);
    }
}

/// Whether `error` says that another program holds something of the folder at this moment.
fn is_held_up(error: &WriteError) -> bool {
    let WriteError::Io { kind, os_code, .. } = error else {
        return false;
    };
    // What Windows answers then: `ERROR_ACCESS_DENIED`, `ERROR_SHARING_VIOLATION` and
    // `ERROR_LOCK_VIOLATION`.
    let on_windows = cfg!(windows) && matches!(os_code, Some(5 | 32 | 33));
    on_windows || *kind == ErrorKind::ResourceBusy
}

/// Why the folder of `run`, the run `run_id`, still has its name after `error`.
fn not_hidden(run_id: &str, run: &Removable, error: WriteError) -> CoreError {
    let WriteError::Io { detail, .. } = &error else {
        return error.into();
    };
    if is_held_up(&error) {
        return RunRemovalError::HeldOpen {
            run: run_id.to_owned(),
            file: held_open(run).unwrap_or_else(|| run_folder(run_id)),
            reason: detail.clone(),
        }
        .into();
    }
    CoreError::Io {
        operation: "giving another name to the folder",
        path: run.folder.display().to_string(),
        detail: detail.clone(),
    }
}

/// The first file or folder of `run` that another program holds, if the system says it: a program
/// that lets others remove what it has open is not told from one that has nothing open.
#[cfg(windows)]
fn held_open(run: &Removable) -> Option<String> {
    /// `ERROR_SHARING_VIOLATION`.
    const SHARING_VIOLATION: i32 = 32;
    let mut entries = run.contents.files.iter().chain(&run.contents.folders);
    let held = entries.find(|entry| {
        easylabs_caps::names::open_name(&entry.path)
            .is_err_and(|error| error.raw_os_error() == Some(SHARING_VIOLATION))
    });
    held.map(|entry| entry.shown.clone())
}

/// Nothing: elsewhere an open file keeps no folder from getting another name.
#[cfg(not(windows))]
fn held_open(_run: &Removable) -> Option<String> {
    None
}

/// What became of the folder of a removed run.
#[derive(Default)]
struct Finished {
    /// The bytes of the files that went.
    bytes: u64,
    /// What stays for now, by its path inside the project.
    left: Vec<String>,
}

/// Finishes every removal of a run that was ended in between in `project`, without waiting for a
/// program that holds something of it.
fn finish_all(project: &Project) -> Result<(), CoreError> {
    let max_path_bytes = project.limits.graph.max_text_bytes;
    let runs = resolve_in_project(&project.folder, RUNS_FOLDER, max_path_bytes)?;
    let failed = |error: io::Error| CoreError::io("reading the folder", &runs, &error);
    let entries = match fs::read_dir(&runs) {
        Err(error) if nothing_at(&runs, &error) => return Ok(()),
        entries => entries.map_err(failed)?,
    };
    // Read to its end first: the folder changes while they go.
    let mut rests = Vec::new();
    for entry in entries {
        let entry = entry.map_err(failed)?;
        let hidden = entry
            .file_name()
            .to_str()
            .and_then(|name| Hidden::named(&runs, name));
        let is_folder = fs::symlink_metadata(entry.path())
            .is_ok_and(|found| found.is_dir() && !is_link(&found));
        rests.extend(hidden.filter(|_| is_folder));
    }
    for hidden in &rests {
        finish(project, hidden, RetryLimits::NONE);
    }
    Ok(())
}

/// Does what is left of a removal once the folder of the run is `hidden`: the groups forget the
/// run, its files go, and the folder last. What cannot be done now stays for the next time, and so
/// does the folder, whose name says what is to be done. What another program holds is waited for
/// within `patience`.
fn finish(project: &Project, hidden: &Hidden, mut patience: RetryLimits) -> Finished {
    // A run of the name can be there: elsewhere than on Windows, a rename that was cut off leaves
    // an empty folder beside it. Then the groups name what is there.
    let removed = is_missing(&hidden.path.with_file_name(&hidden.run_id));
    let forgotten = !removed || seed_group::forget_run(project, &hidden.run_id).is_ok();
    let mut finished = Finished::default();
    let contents = match look_into(&hidden.path, &hidden.shown) {
        Ok(contents) => contents,
        // Another program cleared it away.
        Err(_) if is_missing(&hidden.path) => return finished,
        Err(_) => {
            finished.left.push(hidden.shown.clone());
            return finished;
        }
    };
    for file in &contents.files {
        crash_points::reached("removing a file of a removed run", || {});
        if remove_file(&file.path, &patience).is_ok() {
            finished.bytes = finished.bytes.saturating_add(file.bytes);
        } else {
            finished.left.push(file.shown.clone());
            // Whatever holds one file often holds others, and nobody waits for each.
            patience = RetryLimits::NONE;
        }
    }
    // Somebody put it there after the last look.
    finished.left.extend(contents.foreign);
    if !finished.left.is_empty() {
        patience = RetryLimits::NONE;
    }
    for folder in contents.folders.iter().rev() {
        crash_points::reached("removing a folder of a removed run", || {});
        // One that is not empty holds something that stays, or falls with the last step.
        let _ = remove_folder(&folder.path, &patience);
    }
    if finished.left.is_empty() && forgotten {
        crash_points::reached("removing the last folder of a removed run", || {});
        if remove_folder(&hidden.path, &patience).is_err() {
            finished.left.push(hidden.shown.clone());
        }
    }
    finished
}

/// Removes the folder `path` if nothing is in it. On Windows a file that is being removed stays in
/// its folder until every program closed it, so an attempt is repeated there within `patience`.
fn remove_folder(path: &Path, patience: &RetryLimits) -> io::Result<()> {
    let started = Instant::now();
    let mut pause = patience.first_pause;
    let mut marked = is_marked(path);
    loop {
        let error = match fs::remove_dir(path) {
            Err(error) if !nothing_at(path, &error) => error,
            _ => return Ok(()),
        };
        if std::mem::take(&mut marked) && unmark(path).is_ok() {
            continue;
        }
        if !cfg!(windows) || started.elapsed() >= patience.total {
            return Err(error);
        }
        thread::sleep(pause);
        pause = pause.saturating_mul(2).min(patience.longest_pause);
    }
}

/// Whether the folder `path` has the mark that a folder with a look of its own gets on Windows,
/// from the Explorer or a program that keeps folders the same on several computers. It protects
/// nothing, but Windows removes no folder that has it.
fn is_marked(path: &Path) -> bool {
    cfg!(windows)
        && fs::symlink_metadata(path)
            .is_ok_and(|found| found.permissions().readonly() && !is_link(&found))
}

/// Takes the mark of [`is_marked`] away from the folder `path`.
fn unmark(path: &Path) -> io::Result<()> {
    let mut permissions = fs::symlink_metadata(path)?.permissions();
    // Only on Windows, where it is one mark; elsewhere it would let everyone write.
    #[allow(clippy::permissions_set_readonly_false)]
    permissions.set_readonly(false);
    fs::set_permissions(path, permissions)
}

#[cfg(test)]
mod tests {
    use super::{Hidden, Place};
    use std::path::Path;

    #[test]
    fn the_name_of_a_removed_run_says_which_one_it_was() {
        let runs = Path::new("runs");
        for run_id in ["run-20261223-015100", "run-20261223-015100-2", "a", "_1"] {
            for number in [1, 9, 1000] {
                let hidden = Hidden::new(runs, number, run_id);
                let name = hidden.path.file_name().unwrap().to_str().unwrap();
                assert!(
                    easylabs_ir::check_file_identifier(name, 1 << 10).is_err(),
                    "{name} is the name of a run"
                );
                assert_eq!(hidden.shown, format!("runs/{name}"));
                let read = Hidden::named(runs, name).unwrap();
                assert_eq!((read.run_id.as_str(), read.path), (run_id, hidden.path));
            }
        }
        for name in [
            "run-1",
            ".removed-",
            ".removed-1",
            ".removed-1-",
            ".removed--run-1",
            ".removed-+1-run-1",
            ".removed-01-run-1",
            ".removed-4294967296-run-1",
            ".removed-1-2run",
            ".removed-1-..",
            ".removed-1-con",
            ".Removed-1-run-1",
        ] {
            assert!(Hidden::named(runs, name).is_none(), "{name}");
        }
    }

    /// The names every writer of the folder of a run gives, and some that only look like them.
    #[test]
    fn a_place_knows_the_files_a_run_has_there() {
        for (place, own, foreign) in [
            (
                Place::Run,
                &["run.lock", "events.torn-3.jsonl", ".recipe.json.1.2.tmp"][..],
                &["", "events.torn-3", "recipe", ".recipe.json.1.tmp", ".git"][..],
            ),
            (
                Place::Blocks,
                &["a.b.toml", "a.block.json", "_x-1.rhai"],
                &[".toml", "1.toml", "a.json", "a.formula.origin"],
            ),
            (
                Place::CheckpointsOfPart,
                &["step0.safetensors", "._step10.safetensors", "Thumbs.db"],
                &["step.safetensors", "step010.safetensors", "step1.pt"],
            ),
            (
                Place::FilesOfPart,
                &["adapter.safetensors", "preference-reference.safetensors"],
                &["adapter", "merged-weights.safetensors"],
            ),
            (
                Place::Exchange,
                &["part1.jsonl", "part10.whole-2.jsonl", "part2.order.json"],
                &["part0.jsonl", "part.jsonl", "part1.whole-.jsonl", "part1"],
            ),
            (
                Place::Staging,
                &[
                    "step3.safetensors.part",
                    ".step3.odd",
                    "adapter.safetensors",
                ],
                &["steps.txt", "step", "adapters.txt", "plan.md"],
            ),
            (Place::Checkpoints, &[".DS_Store"], &["step1.safetensors"]),
        ] {
            for name in own {
                assert!(place.holds(name), "{place:?} {name}");
            }
            for name in foreign {
                assert!(!place.holds(name), "{place:?} {name}");
            }
        }
    }
}
