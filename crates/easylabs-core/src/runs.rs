//! What the runs of a project say about themselves: a short line for each, and everything
//! about one.
//!
//! Every file of a run folder is read as untrusted: a damaged manifest or log turns into a
//! problem of that run, never into a failure of the whole list, and never into a result.
//!
//! # The one table
//!
//! The state of a run is decided here, by [`assess`], and only here: the list of the runs,
//! the details of one, its events and the continuation of a run all go through it. Its
//! inputs are the files of the run folder; its output is exactly one state.
//!
//! "Proven" means a chain without a gap, each link checked by a checksum the link before it
//! holds: the manifest pins the copies (recipe, graph, dataset, block sources); every start
//! in the log pins the whole manifest (`inputs_sha256`, which the core writes), so also the
//! engine, the device, the profile and the limits it records; the log pins its checkpoints
//! by their checksums; the last of them proves where the run stands. Every segment computes
//! under the limits the manifest records, so the record holds for all of them.
//!
//! | Input | Values |
//! |---|---|
//! | manifest | missing · damaged (unreadable, invalid, names another run) · valid |
//! | copies | missing · as the manifest pins them · other |
//! | log | missing · empty · only a torn rest · valid lines up to step n · a broken line · cut at a line end |
//! | binding of the log | every start pins the manifest · a start pins none (an older log) · a start pins another manifest · the first start names another device than the manifest |
//! | checkpoints | none · those the log records · one of a step the log records but not as a checkpoint · one of a later step · one in a folder no segment counts · last recorded one changed · last recorded one missing |
//! | file that proves a finish | missing · as recorded · changed |
//! | lock | free · held |
//!
//! | Files | State |
//! |---|---|
//! | no manifest, log missing, empty, only a torn rest or only the start at step 0, no checkpoint, lock held | running (its files are being made) |
//! | the same, lock free | no run: its job ended before it made the record; the folder is not listed |
//! | no manifest otherwise | damaged: the run lost its record |
//! | manifest damaged, a copy missing or other than pinned | damaged |
//! | log missing, empty, only a torn rest, or no start | damaged: the run lost its history (never "from step 0") |
//! | a broken line, a rule of a run broken, more segments than a run folder may hold folders | damaged |
//! | a start that pins no manifest or another one, or a first start on another device than the manifest names | damaged: nothing binds the run to its record |
//! | a file under `checkpoints/` that is not a checkpoint of a step its segment records | damaged: the log does not hold the work of the run |
//! | the last recorded checkpoint missing or changed | damaged |
//! | log ends in a finish, its checkpoint missing or changed | damaged (the finish is unproven) |
//! | log ends in a finish, the recipe trains an adapter, its file not recorded, missing or changed | damaged (the finish is unproven) |
//! | the log records an adapter the recipe does not train, or a reference of preference pairs without a recipe on pairs | damaged |
//! | the recipe trains on preference pairs, the log records a checkpoint, the reference not recorded, missing or changed | damaged |
//! | a file under `files/` that is neither the adapter of a segment that reached the last step nor the reference of one that began at step 0 | damaged: the log does not hold the work of the run |
//! | everything proven, log ends in a finish | finished |
//! | everything proven, log ends in a failure / a cancel | failed / cancelled: continued from the last checkpoint (or step 0 without one) |
//! | everything proven, log ends without a final event, lock held | running |
//! | everything proven, log ends without a final event, lock free | interrupted: continued from the last checkpoint (or step 0 without one) |
//!
//! The lock never hides a damage, and a log that ended says how the run ended also while a
//! look at it holds the lock. The lock counts as held if it was held before the log was read
//! or after: a run whose job ends in between is never called interrupted.
//!
//! A job writes the files of a run in an order that leaves every stop, at any write, in one
//! of the rows above that is not damaged: the copies, then the log with the start, then the
//! manifest, then the work. Only the core names a checkpoint. The worker writes each one to
//! `staging/`, a folder no reader looks into; the core checks it there, gives it its name
//! `checkpoints/part<k>/step<n>.safetensors` (`k` counts the starts of the log) and then
//! records it. The log records a step before its checkpoint, so a stop anywhere in between
//! leaves a checkpoint of a step the log records, never one of a later step. That is the
//! rule for the folder: every file under `checkpoints/part<k>/` is a checkpoint of a step
//! after the start of segment `k` and up to its last recorded step. Whether the log records
//! a checkpoint itself is checked for the last one, which proves where the run stands. A
//! file of a later step, in the folder of a segment the log does not hold, or under another
//! name, is work the log does not hold; an empty folder is none. Of each folder only its
//! lowest and its highest step are kept, so a run with any number of checkpoints is read in
//! the same memory. A checkpoint before the last one may be gone: nothing goes on from it, and
//! [`Core::remove_spare_checkpoints`](crate::Core::remove_spare_checkpoints) frees its space.
//!
//! The file of a trained adapter goes the same way, to `files/part<k>/adapter.safetensors`,
//! after the checkpoint of the last step. A stop before the log records it leaves a file of a
//! segment that reached the last step, which is accepted; the run then saves its adapter once
//! more. The file counts only for a finish: a run is continued from its checkpoint alone.
//!
//! The folder of the checkpoints is read before the log. A checkpoint gets its name only
//! after the log records its step, so every file seen first is of a step the log read
//! afterwards records, also while a job goes on with the run: a run that computes is never
//! seen in a state it did not pass through.
//!
//! Whether a run can be continued now ([`RunSummary::resumable`]) is decided apart from its
//! state: the state is what the files prove, under the limits the run was made with; a
//! continuation computes under the limits in effect now, which may be stricter.

use crate::{
    CoreError, Failure, Left, Project, RemotePlace,
    elsewhere::{NOTE_FILE, Note},
    file_mark,
    log_scan::{CheckpointRecord, LogSummary, read_log},
    own_blocks::check_copies,
    project::most_listed,
    run_folder::{self, CHECKPOINTS_FOLDER, FILES_FOLDER, RUNS_FOLDER, run_folder},
    saved_file::is_missing,
    text::clean_text,
};
use easylabs_ir::{
    CheckpointRef, DatasetFormat, DatasetManifest, Event, EventLog, Graph, Hardware, JsonFile,
    Limits, Recipe, RunFileKind, RunManifest, RunStatus, StartRecord, StartWeights,
    check_file_identifier, read_in_project, resolve_in_project, verify_file,
};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::Path,
};

/// The state of a run, as the core reads it from the folder of the run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RunState {
    /// A job of this or another program works on the run now: it holds the lock of the
    /// run.
    Running,
    /// No job works on the run and its log ends without a final event: its worker or
    /// program stopped without a word (a crash, a power cut, an ended program). It can be
    /// continued from its last checkpoint.
    Interrupted,
    /// The run reached the steps its recipe plans; its log and the checkpoint of its last
    /// step prove it.
    Finished,
    /// The run stopped with an error; it can be continued from its last checkpoint.
    Failed,
    /// The run was stopped on request; it can be continued from its last checkpoint.
    Cancelled,
    /// The files of the run cannot be read or contradict each other; the summary names
    /// the problem with its code. Nothing of the run counts as a result, and it is not
    /// continued.
    Damaged,
}

/// A run, as a list shows it.
#[derive(Debug, Clone, PartialEq)]
pub struct RunSummary {
    /// The name of the run.
    pub run_id: String,
    /// The state of the run.
    pub state: RunState,
    /// When the run was made, as its manifest records it.
    pub created_utc: Option<String>,
    /// The steps the recipe of the run plans.
    pub steps: Option<u64>,
    /// The steps done according to the last event.
    pub last_step: Option<u64>,
    /// The loss of the last step.
    pub last_loss: Option<f64>,
    /// The step of the last checkpoint; a run that is not finished continues from it.
    pub checkpoint_step: Option<u64>,
    /// The number of segments the run was computed in.
    pub segments: u64,
    /// Code and message of the failure the log records last.
    pub last_failure: Option<Failure>,
    /// Why the run is damaged, if it is ([`RunState::Damaged`]).
    pub problem: Option<Failure>,
    /// Whether a job can continue the run now: it is interrupted, failed or cancelled, no
    /// job holds its lock, the project may run, and the record and the copies of the run
    /// keep the limits of the profile in effect now. A run made under freer limits keeps
    /// its state, but is not continued under stricter ones. One that may still compute on
    /// another machine, or whose files may lie there, is not continued before someone connected
    /// to it or gave it up there; nor is one of which nobody can read whether that is so.
    pub resumable: bool,
    /// The other machine that computed the last segment of the run or may still compute it;
    /// none for this computer. A run that no job works on and that may still be there
    /// ([`Left::Run`](crate::Left::Run)) is not interrupted for sure:
    /// [`Core::reconnect_run`](crate::Core::reconnect_run) finds out.
    pub remote: Option<RemotePlace>,
}

/// Everything about one run that is not damaged. Every text in it is cleaned of control
/// characters and shortened, those of the manifest and the recipe too: they are passed on
/// to be shown, not to be written back.
#[derive(Debug, Clone, PartialEq)]
pub struct RunDetail {
    /// The short line of the run.
    pub summary: RunSummary,
    /// The manifest of the run.
    pub manifest: RunManifest,
    /// The copy of the recipe the run is computed from.
    pub recipe: Recipe,
    /// What the event log says.
    pub log: LogSummary,
}

/// What the files of a run prove, once [`assess`] found the chain without a gap.
#[derive(Debug)]
pub(crate) struct Assessed {
    /// The manifest, checked with the limits it records.
    pub(crate) manifest: RunManifest,
    /// The copy of the recipe, as the manifest pins it.
    pub(crate) recipe: Recipe,
    /// What the log says.
    pub(crate) log: LogSummary,
    /// The state of the run.
    pub(crate) state: RunState,
    /// The device of the segment that wrote the last checkpoint, if there is one.
    pub(crate) checkpoint_device: Option<String>,
}

/// The names of the runs of `project`, newest last, at most [`most_listed`] of them (the
/// newest ones). Entries that are not folders with a run name are left out.
pub(crate) fn run_names(project: &Path, limits: &Limits) -> Result<Vec<String>, CoreError> {
    let folder = resolve_in_project(project, RUNS_FOLDER, limits.graph.max_text_bytes)?;
    let entries = match fs::read_dir(&folder) {
        Ok(entries) => entries,
        Err(error) if easylabs_ir::nothing_at(&folder, &error) => return Ok(Vec::new()),
        Err(error) => return Err(CoreError::io("reading the folder", &folder, &error)),
    };
    let mut names = BTreeSet::new();
    for entry in entries {
        let entry = entry.map_err(|error| CoreError::io("reading the folder", &folder, &error))?;
        let is_folder = entry.file_type().is_ok_and(|kind| kind.is_dir());
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        if !is_folder || check_file_identifier(&name, limits.graph.max_identifier_bytes).is_err() {
            continue;
        }
        names.insert(name);
        if names.len() > most_listed(limits) {
            names.pop_first();
        }
    }
    Ok(names.into_iter().collect())
}

/// The files of a run that tell how it stands: what a list says of a run changes only with them
/// and with its lock. What a run offers besides, such as its earlier checkpoints, changes also
/// with the files in its folder of checkpoints.
const TELLING_FILES: [&str; 3] = ["manifest.json", "events.jsonl", NOTE_FILE];

/// The mark of every run of `project`, by the name of the run; see
/// [`Core::run_marks`](crate::Core::run_marks).
pub(crate) fn marks(project: &Project) -> Result<BTreeMap<String, String>, CoreError> {
    let names = run_names(&project.folder, &project.limits)?;
    let marked = names.into_iter().map(|run_id| {
        let mark = mark(project, &run_id);
        (run_id, mark)
    });
    Ok(marked.collect())
}

/// The mark of the run `run_id`: a line for each of the [`TELLING_FILES`] it has, one for its
/// checkpoints, and one more while a job holds its lock. A file that leads out of its place counts
/// as not there.
fn mark(project: &Project, run_id: &str) -> String {
    let (root, limits) = (&project.folder, &project.limits);
    let mut mark = String::new();
    for name in TELLING_FILES {
        let relative = format!("{}/{name}", run_folder(run_id));
        let found = resolve_in_project(root, &relative, limits.graph.max_text_bytes)
            .ok()
            .and_then(|path| fs::symlink_metadata(path).ok());
        if let Some(found) = found {
            mark.push_str(&file_mark::line(name, &found));
        }
    }
    mark.push_str(&checkpoints_line(root, run_id, limits));
    if run_folder::in_use(root, run_id, limits).unwrap_or(true) {
        mark.push_str("in use\n");
    }
    mark
}

/// A line about the checkpoints of the run `run_id`: how many folders and how many files there
/// are. They are counted and not looked at. The log tells of every checkpoint that came, but not
/// of one that was removed to free its space.
fn checkpoints_line(project: &Path, run_id: &str, limits: &Limits) -> String {
    let relative = format!("{}/{CHECKPOINTS_FOLDER}", run_folder(run_id));
    // A folder that cannot be read counts as empty. An error ends the reading: Windows may report
    // the same one again and again.
    let entries = |folder: &Path| {
        let read = fs::read_dir(folder).into_iter().flatten();
        read.map_while(Result::ok)
    };
    let (mut parts, mut files) = (0_usize, 0_usize);
    if let Ok(folder) = resolve_in_project(project, &relative, limits.graph.max_text_bytes) {
        for part in entries(&folder) {
            parts += 1;
            if part.file_type().is_ok_and(|kind| kind.is_dir()) {
                files += entries(&part.path()).count();
            }
        }
    }
    format!("{CHECKPOINTS_FOLDER}\n{parts}\n{files}\n")
}

/// The short line of the run `run_id`, its state by [`assess`]; none for a folder that holds
/// no run (its job ended before it made the record, or it is gone). Whether it can be
/// continued now is judged with the limits of the profile in effect on a machine with
/// `hardware`.
pub(crate) fn summary(project: &Project, run_id: &str, hardware: &Hardware) -> Option<RunSummary> {
    match detail(project, run_id, hardware) {
        Ok(detail) => Some(detail.summary),
        Err(error) => {
            let mut summary = log_only(project, run_id);
            if being_made(project, run_id) {
                summary.state = RunState::Running;
            } else if matches!(error, CoreError::UnknownRun { .. }) {
                // A run that did not begin yet when the connection to its machine broke, or whose
                // files could not be removed there.
                let there = |place: &RemotePlace| place.left != Left::Nothing;
                if !summary.remote.as_ref().is_some_and(there) {
                    return None;
                }
                summary.state = RunState::Interrupted;
            } else {
                summary.state = RunState::Damaged;
                summary.problem = Some(Failure::from(&error));
            }
            Some(summary)
        }
    }
}

/// Whether a run in `state` with `manifest` and `recipe` can be continued now.
fn resumable(
    project: &Project,
    run_id: &str,
    manifest: &RunManifest,
    recipe: &Recipe,
    state: RunState,
    hardware: &Hardware,
) -> bool {
    let can_go_on = matches!(
        state,
        RunState::Interrupted | RunState::Failed | RunState::Cancelled
    );
    let Some(profile) = project.effective.profile() else {
        return false;
    };
    // A job that holds the lock refuses a second one, whatever the log says.
    let free = !run_folder::in_use(&project.folder, run_id, &project.limits).unwrap_or(true);
    can_go_on
        && free
        && check_now(
            &project.folder,
            run_id,
            manifest,
            recipe,
            &profile.limits(hardware),
        )
        .is_ok()
}

/// What can be told from the log alone, when the other files of the run are not readable.
/// The state is left to the caller.
fn log_only(project: &Project, run_id: &str) -> RunSummary {
    let mut summary = RunSummary {
        run_id: run_id.to_owned(),
        state: RunState::Damaged,
        created_utc: None,
        steps: None,
        last_step: None,
        last_loss: None,
        checkpoint_step: None,
        segments: 0,
        last_failure: None,
        problem: None,
        resumable: false,
        remote: None,
    };
    let limits = &project.limits;
    if let Ok(log) = scan_run_log(project, run_id, None, limits, &mut |_| {}) {
        fill(&mut summary, &log);
    }
    match Note::glance(&project.folder, run_id, limits) {
        Ok(Some(note)) => {
            summary.remote = note.place(summary.segments);
            summary.created_utc = note.draft.map(|draft| draft.created_utc);
        }
        Ok(None) => {}
        Err(_) => summary.remote = Some(RemotePlace::unknown()),
    }
    summary
}

fn fill(summary: &mut RunSummary, log: &LogSummary) {
    summary.last_step = log.last_step;
    summary.last_loss = log.last_loss.map(|(_, loss)| loss);
    summary.checkpoint_step = log.last_checkpoint.as_ref().map(|record| record.step);
    summary.segments = log.segments;
    summary.last_failure = log
        .last_failure
        .as_ref()
        .map(|(code, message)| Failure::new(code.clone(), message.clone()));
}

/// Reads the log of `run_id` under the rules of a run with `planned` steps and passes every
/// event to `visit`.
fn scan_run_log(
    project: &Project,
    run_id: &str,
    planned: Option<u64>,
    limits: &Limits,
    visit: &mut dyn FnMut(&Event),
) -> Result<LogSummary, CoreError> {
    let root = &project.folder;
    run_folder::existing(root, run_id, limits)?;
    let relative = format!("{}/events.jsonl", run_folder(run_id));
    let path = resolve_in_project(root, &relative, limits.graph.max_text_bytes)?;
    Ok(read_log(
        &path,
        run_id,
        planned,
        limits.files.max_streamed_bytes,
        visit,
    )?)
}

/// Reads the log of `run_id` under the rules of its run and passes every event to `visit`;
/// an error if the run is damaged ([`assess`]).
pub(crate) fn run_events(
    project: &Project,
    run_id: &str,
    limits: &Limits,
    visit: &mut dyn FnMut(&Event),
) -> Result<LogSummary, CoreError> {
    assess(&project.folder, run_id, limits, visit).map(|assessed| assessed.log)
}

/// Whether what `event` of the run `run_id` tells of is still there. Only a checkpoint before the
/// last one can be gone while the run is whole: a person can free its space
/// ([`Core::remove_spare_checkpoints`](crate::Core::remove_spare_checkpoints)), and the log goes
/// on telling that it was made. Whoever offers checkpoints leaves such a one out.
pub(crate) fn is_there(project: &Path, run_id: &str, limits: &Limits, event: &Event) -> bool {
    let Event::Checkpoint { file, .. } = event else {
        return true;
    };
    let relative = format!("{}/{file}", run_folder(run_id));
    let path = resolve_in_project(project, &relative, limits.graph.max_text_bytes);
    !path.is_ok_and(|path| easylabs_ir::is_missing(&path))
}

/// The highest step of which the run `run_id` has the file of a checkpoint; none without such a
/// file, and neither if nobody can say it.
pub(crate) fn last_step_there(project: &Path, run_id: &str, limits: &Limits) -> Option<u64> {
    let parts = checkpoint_folders(project, run_id, limits, limits.files.max_entries).ok()?;
    let highest = parts.iter().filter_map(|part| part.steps);
    highest.map(|(_, high)| high).max()
}

/// Whether a job holds the lock of the run `run_id` while it is still making the files of a
/// new run: the folder holds no run yet ([`never_made`]). A lock alone proves nothing: a run
/// that has its record is never "being made".
fn being_made(project: &Project, run_id: &str) -> bool {
    never_made(&project.folder, run_id, &project.limits)
        && run_folder::in_use(&project.folder, run_id, &project.limits).unwrap_or(false)
}

/// Whether the folder of the run `run_id` holds no run: its job ended, or has not yet come
/// to the point, where it writes the record. A job writes the start to the log, then the
/// manifest, and only then anything of the work, so such a folder has no manifest, a log
/// that holds at most the start at step 0 (missing, empty, only the rest of a line, or the
/// start alone), and no checkpoint; besides, copies at most, which are not work. Whatever a
/// worker left in `staging/` is no checkpoint.
pub(crate) fn never_made(project: &Path, run_id: &str, limits: &Limits) -> bool {
    let relative = format!("{}/manifest.json", run_folder(run_id));
    let no_manifest = resolve_in_project(project, &relative, limits.graph.max_text_bytes)
        .is_ok_and(|path| easylabs_ir::is_missing(&path));
    // A missing log is read as one without events.
    let at_most_the_start = || {
        let relative = format!("{}/events.jsonl", run_folder(run_id));
        resolve_in_project(project, &relative, limits.graph.max_text_bytes)
            .ok()
            .and_then(|path| {
                read_log(
                    &path,
                    run_id,
                    None,
                    limits.files.max_streamed_bytes,
                    &mut |_| {},
                )
                .ok()
            })
            .is_some_and(|log| {
                log.segments == 0 || (log.lines == 1 && !log.torn_tail && log.last_step == Some(0))
            })
    };
    run_folder::existing(project, run_id, limits).is_ok()
        && no_manifest
        && at_most_the_start()
        && trace_of_work(project, run_id, limits).is_ok_and(|trace| trace.is_none())
}

/// The manifest of `run_id` and its copy of the recipe. Each is checked on its own, with
/// the limits the run was made with, and every copy of the run folder is checked against
/// the manifest: the recipe, the graph, the dataset and the project blocks.
fn read_record(
    project: &Path,
    run_id: &str,
    limits: &Limits,
) -> Result<(RunManifest, Recipe), CoreError> {
    let root = project;
    run_folder::existing(root, run_id, limits)?;
    let folder = run_folder(run_id);
    let read = |name: &str| {
        read_in_project(
            root,
            &format!("{folder}/{name}"),
            limits.graph.max_text_bytes,
            crate::project_write::json_bytes(limits),
        )
    };
    let manifest = RunManifest::from_json(&read("manifest.json")?)?;
    if manifest.run_id != run_id {
        return Err(CoreError::RunMismatch {
            run: run_id.to_owned(),
            detail: format!("the manifest names the run \"{}\"", manifest.run_id),
        });
    }
    manifest.check(&manifest.limits)?;
    let recipe = Recipe::from_json(&read("recipe.json")?)?;
    recipe.check(&manifest.limits)?;
    let graph = Graph::from_json(&read("graph.json")?)?;
    let dataset = DatasetManifest::from_json(&read("dataset.json")?)?;
    for (what, found, recorded) in [
        (
            "recipe.json",
            recipe.fingerprint()?,
            &manifest.recipe_sha256,
        ),
        ("graph.json", graph.fingerprint()?, &manifest.graph_sha256),
        (
            "dataset.json",
            dataset.fingerprint()?,
            &manifest.dataset_sha256,
        ),
    ] {
        if found != *recorded {
            return Err(CoreError::RunMismatch {
                run: run_id.to_owned(),
                detail: format!("the copy {what} has another fingerprint than recorded"),
            });
        }
    }
    for source in &manifest.blocks {
        check_copies(root, run_id, &folder, source, limits)?;
    }
    Ok((manifest, recipe))
}

/// Where the model of a run comes from, as the record of the run says.
#[derive(Debug)]
pub(crate) struct Origin {
    /// What the run started from; none for random numbers.
    pub(crate) start: Option<StartRecord>,
    /// The name of the dataset, if the run learned token ids: examples of numbers, neither
    /// plain text nor preference pairs, which both reach a model byte by byte.
    pub(crate) token_ids: Option<String>,
    /// The checksum of the data the run learned from.
    pub(crate) learned: Option<String>,
}

/// What the run `run_id` began with, as [`said_start`] finds it. For a look at many runs: none
/// also stands for a run whose files cannot be read.
pub(crate) fn named_start(project: &Path, run_id: &str, limits: &Limits) -> Option<StartWeights> {
    said_start(project, run_id, limits).ok().flatten()
}

/// A file of the project that is there and cannot be read as what it should be.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Unread {
    /// The file, inside the project.
    pub(crate) file: String,
    /// Why it cannot be read.
    pub(crate) reason: String,
}

/// What something begins with as its files say it, none for random numbers; or else those of its
/// files that are there and cannot be read, never none.
pub(crate) type SaidStart = Result<Option<StartWeights>, Vec<Unread>>;

/// What the run `run_id` began with, as the first of its files that can be read says it: its
/// record, the note about the machine it was sent to before it had one, or its copy of the
/// recipe. Nothing is checked. A run that has none of them began with nothing.
pub(crate) fn said_start(project: &Path, run_id: &str, limits: &Limits) -> SaidStart {
    let mut unread = Vec::new();
    let record = |bytes: &[u8]| RunManifest::from_json(bytes);
    match file_of_run(project, run_id, "manifest.json", limits, record) {
        Ok(Some(record)) => return Ok(record.start.map(|start| start.source)),
        Ok(None) => {}
        Err(file) => unread.push(file),
    }
    match Note::glance(project, run_id, limits) {
        Ok(note) => {
            if let Some(draft) = note.and_then(|note| note.draft) {
                return Ok(draft.start.map(|start| start.source));
            }
        }
        Err(error) => unread.push(Unread {
            file: format!("{}/{NOTE_FILE}", run_folder(run_id)),
            reason: error.to_string(),
        }),
    }
    let recipe = |bytes: &[u8]| Recipe::from_json(bytes);
    match file_of_run(project, run_id, "recipe.json", limits, recipe) {
        Ok(Some(recipe)) => return Ok(recipe.start),
        Ok(None) => {}
        Err(file) => unread.push(file),
    }
    if unread.is_empty() {
        Ok(None)
    } else {
        Err(unread)
    }
}

/// The file `name` in the folder of the run `run_id` as `read` understands it; none if nothing
/// is there.
fn file_of_run<T, E: std::fmt::Display>(
    project: &Path,
    run_id: &str,
    name: &str,
    limits: &Limits,
    read: impl FnOnce(&[u8]) -> Result<T, E>,
) -> Result<Option<T>, Unread> {
    let file = format!("{}/{name}", run_folder(run_id));
    let max_bytes = crate::project_write::json_bytes(limits);
    let bytes = read_in_project(project, &file, limits.graph.max_text_bytes, max_bytes);
    let reason = match bytes {
        Ok(bytes) => match read(&bytes) {
            Ok(content) => return Ok(Some(content)),
            Err(error) => error.to_string(),
        },
        Err(error) if !is_missing(project, &file, limits).unwrap_or(false) => error.to_string(),
        Err(_) => return Ok(None),
    };
    Err(Unread { file, reason })
}

/// The checksum of the part of `dataset` a run learns from.
pub(crate) fn learned_part(dataset: &DatasetManifest) -> Option<&str> {
    let mut splits = dataset.splits.iter();
    let part = splits.find(|split| split.name == easylabs_data::TRAIN_SPLIT)?;
    Some(&part.sha256)
}

/// Where the model of the run `run_id` comes from. Reads neither the log nor the checkpoints,
/// so it also answers for a run that is damaged there.
pub(crate) fn origin(project: &Path, run_id: &str, limits: &Limits) -> Result<Origin, CoreError> {
    // The copy of the dataset is held to the record there.
    let (manifest, recipe) = read_record(project, run_id, limits)?;
    let dataset = DatasetManifest::from_json(&read_in_project(
        project,
        &format!("{}/dataset.json", run_folder(run_id)),
        limits.graph.max_text_bytes,
        crate::project_write::json_bytes(limits),
    )?)?;
    let numbers = dataset.format == DatasetFormat::JsonLines && recipe.preference.is_none();
    Ok(Origin {
        start: manifest.start,
        learned: learned_part(&dataset).map(str::to_owned),
        token_ids: numbers.then_some(dataset.name),
    })
}

/// The copy of the graph the run `run_id` was computed from, as its manifest pins it; none if
/// the folder of the run holds no such copy. Unlike [`detail`], this reads neither the log nor
/// the checkpoints, so it also answers for a run that is damaged elsewhere.
pub(crate) fn graph(project: &Project, run_id: &str) -> Result<Option<Graph>, CoreError> {
    let (root, limits) = (&project.folder, &project.limits);
    run_folder::existing(root, run_id, limits)?;
    let folder = run_folder(run_id);
    let copy = format!("{folder}/graph.json");
    let path = resolve_in_project(root, &copy, limits.graph.max_text_bytes)?;
    if easylabs_ir::is_missing(&path) {
        return Ok(None);
    }
    let read = |relative: &str| {
        read_in_project(
            root,
            relative,
            limits.graph.max_text_bytes,
            crate::project_write::json_bytes(limits),
        )
    };
    let manifest = RunManifest::from_json(&read(&format!("{folder}/manifest.json"))?)?;
    let graph = Graph::from_json(&read(&copy)?)?;
    if graph.fingerprint()? != manifest.graph_sha256 {
        return Err(CoreError::RunMismatch {
            run: run_id.to_owned(),
            detail: "the copy graph.json has another fingerprint than recorded".to_owned(),
        });
    }
    Ok(Some(graph))
}

/// Checks that a run with `manifest` and `recipe` can be computed under `limits`, the
/// limits in effect now: the record and the recipe keep them, the copies of graph, dataset
/// and blocks can be read with them, and so can the log and the last checkpoint.
///
/// Returns the limits to go on under: those of the record, with no more memory than there is
/// now. A project goes from one computer to another, and one with less memory computes the same
/// numbers; what does not fit into it says so when it is loaded.
pub(crate) fn check_now(
    project: &Path,
    run_id: &str,
    manifest: &RunManifest,
    recipe: &Recipe,
    limits: &Limits,
) -> Result<Limits, CoreError> {
    let going_on = RunManifest {
        limits: manifest.limits.with_the_memory_of(limits),
        ..manifest.clone()
    };
    going_on.check(limits)?;
    recipe.check(limits)?;
    let folder = run_folder(run_id);
    for name in ["graph.json", "dataset.json"] {
        read_in_project(
            project,
            &format!("{folder}/{name}"),
            limits.graph.max_text_bytes,
            crate::project_write::json_bytes(limits),
        )?;
    }
    for source in &manifest.blocks {
        check_copies(project, run_id, &folder, source, limits)?;
    }
    let log = resolve_in_project(
        project,
        &format!("{folder}/events.jsonl"),
        limits.graph.max_text_bytes,
    )?;
    let size = log
        .metadata()
        .map_err(|error| CoreError::io("reading the event log", &log, &error))?
        .len();
    if size > limits.files.max_streamed_bytes {
        return Err(CoreError::RunMismatch {
            run: run_id.to_owned(),
            detail: format!(
                "its event log holds {size} bytes, more than the {} bytes a run may log in \
                 the profile in effect now",
                limits.files.max_streamed_bytes
            ),
        });
    }
    Ok(going_on.limits)
}

/// Checks that the checkpoint of the last step of a run whose log says it finished is the
/// file the log records.
pub(crate) fn prove_finish(
    project: &Path,
    run_id: &str,
    log: &LogSummary,
    limits: &Limits,
) -> Result<(), CoreError> {
    let unproven = |detail: String| CoreError::FinishUnproven {
        run: run_id.to_owned(),
        detail,
    };
    let Some(record) = &log.last_checkpoint else {
        return Err(unproven("the log records no checkpoint".to_owned()));
    };
    let point = checkpoint_ref(project, run_id, record, limits)
        .map_err(|error| unproven(format!("{error} ({})", error.code())))?;
    point
        .open(limits)
        .map(drop)
        .map_err(|error| unproven(format!("{error} ({})", error.code())))
}

/// Checks what the log says about a trained adapter: only a run whose recipe trains one
/// records its file, and a finish needs that file as it was recorded.
fn prove_adapter(
    project: &Path,
    run_id: &str,
    recipe: &Recipe,
    log: &LogSummary,
    limits: &Limits,
) -> Result<(), CoreError> {
    if recipe.adapter.is_none() {
        return match &log.adapter {
            None => Ok(()),
            Some(_) => Err(CoreError::RunMismatch {
                run: run_id.to_owned(),
                detail: "its event log records a trained adapter, but its recipe trains none"
                    .to_owned(),
            }),
        };
    }
    if log.status != RunStatus::Finished {
        return Ok(());
    }
    let unproven = |detail: String| CoreError::FinishUnproven {
        run: run_id.to_owned(),
        detail,
    };
    let Some(record) = &log.adapter else {
        return Err(unproven(
            "the log records no file of the adapter the run trained".to_owned(),
        ));
    };
    let relative = format!("{}/{}", run_folder(run_id), record.file);
    let path = resolve_in_project(project, &relative, limits.graph.max_text_bytes)
        .map_err(|error| unproven(format!("{error} ({})", error.code())))?;
    let most = limits.files.max_streamed_bytes;
    verify_file(&path, &record.sha256, Some(record.bytes), most)
        .map(drop)
        .map_err(|error| {
            let error = error.with_shown(&relative);
            unproven(format!("{error} ({})", error.code()))
        })
}

/// Checks what the log says about the reference of a run on preference pairs: only a run whose
/// recipe trains on pairs records its file, and a run with a checkpoint needs that file as it
/// was recorded, to go on and to be read.
fn prove_reference(
    project: &Path,
    run_id: &str,
    recipe: &Recipe,
    log: &LogSummary,
    limits: &Limits,
) -> Result<(), CoreError> {
    let damaged = |detail: String| CoreError::RunMismatch {
        run: run_id.to_owned(),
        detail,
    };
    let record = match (&recipe.preference, &log.reference) {
        (None, None) => return Ok(()),
        (None, Some(_)) => {
            return Err(damaged(
                "its event log records a reference of preference pairs, but its recipe trains \
                 on none"
                    .to_owned(),
            ));
        }
        (Some(_), _) if log.last_checkpoint.is_none() => return Ok(()),
        (Some(_), None) => {
            return Err(damaged(
                "its event log records a checkpoint, but no reference its preference pairs were \
                 measured against"
                    .to_owned(),
            ));
        }
        (Some(_), Some(record)) => record,
    };
    let relative = format!("{}/{}", run_folder(run_id), record.file);
    let path = resolve_in_project(project, &relative, limits.graph.max_text_bytes)?;
    let most = limits.files.max_streamed_bytes;
    verify_file(&path, &record.sha256, Some(record.bytes), most)
        .map(drop)
        .map_err(|error| {
            let error = error.with_shown(&relative);
            damaged(format!(
                "the reference of its preference pairs is not the file its event log records: \
                 {error} ({})",
                error.code()
            ))
        })
}

/// The checkpoint `record` of the run `run_id`, its path checked inside the project.
pub(crate) fn checkpoint_ref(
    project: &Path,
    run_id: &str,
    record: &CheckpointRecord,
    limits: &Limits,
) -> Result<CheckpointRef, CoreError> {
    let checkpoint = EventLog {
        events: vec![Event::Checkpoint {
            step: record.step,
            file: record.file.clone(),
            sha256: record.sha256.clone(),
        }],
        torn_tail: false,
    };
    checkpoint
        .resume_point(project, &run_folder(run_id), limits)?
        .ok_or_else(|| CoreError::RunMismatch {
            run: run_id.to_owned(),
            detail: "the log records no checkpoint".to_owned(),
        })
}

/// The steps one segment of a run covers, as its log records them.
#[derive(Debug, Clone, Copy)]
struct Span {
    /// The step it continued from.
    start: u64,
    /// The last step it records.
    last: u64,
}

/// Why the starts of a log do not bind it to the record of its run.
#[derive(Debug, Clone, Copy)]
enum Unbound {
    /// A start pins no record: the log was written before the core recorded it.
    Older,
    /// A start pins another record.
    Other,
    /// The first start names another device than the record.
    FirstDevice,
}

/// What [`assess`] follows while it reads a log.
#[derive(Debug)]
struct Trail {
    /// The fingerprint of the record every start has to pin.
    record: String,
    /// The device the record names for the first segment.
    device: String,
    /// The segments of the log, at most `max_segments`.
    segments: Vec<Span>,
    max_segments: usize,
    /// Whether the log records more segments than that.
    too_many: bool,
    unbound: Option<Unbound>,
    segment_device: Option<String>,
    checkpoint_device: Option<String>,
}

impl Trail {
    /// A trail of the log of a run with the record `manifest`, whose fingerprint is `record`,
    /// that keeps at most `max_segments` segments: a run folder holds one folder of
    /// checkpoints for each, and no more folders than that.
    fn new(record: String, manifest: &RunManifest, max_segments: usize) -> Self {
        Self {
            record,
            device: manifest.device.clone(),
            segments: Vec::new(),
            max_segments,
            too_many: false,
            unbound: None,
            segment_device: None,
            checkpoint_device: None,
        }
    }

    fn take(&mut self, event: &Event) {
        match event {
            Event::Started {
                step,
                device,
                inputs_sha256,
                ..
            } => {
                let unbound = match inputs_sha256 {
                    None => Some(Unbound::Older),
                    Some(found) if *found != self.record => Some(Unbound::Other),
                    Some(_) if self.segments.is_empty() && *device != self.device => {
                        Some(Unbound::FirstDevice)
                    }
                    Some(_) => None,
                };
                if self.unbound.is_none() {
                    self.unbound = unbound;
                }
                self.segment_device = Some(device.clone());
                if self.segments.len() < self.max_segments {
                    self.segments.push(Span {
                        start: *step,
                        last: *step,
                    });
                } else {
                    self.too_many = true;
                }
            }
            Event::Checkpoint { .. } => {
                self.checkpoint_device.clone_from(&self.segment_device);
            }
            other => {
                if let Some(segment) = self.segments.last_mut().filter(|_| !self.too_many) {
                    segment.last = other.step();
                }
            }
        }
    }
}

/// Decides the state of the run `run_id` of the project in `project` by the table of this
/// module, reading its files with `limits`, and passes every event of its log to `visit`,
/// in order (a finish only once it is proven). An error says why the run is damaged.
pub(crate) fn assess(
    project: &Path,
    run_id: &str,
    limits: &Limits,
    visit: &mut dyn FnMut(&Event),
) -> Result<Assessed, CoreError> {
    let damaged = |detail: String| CoreError::RunMismatch {
        run: run_id.to_owned(),
        detail,
    };
    if never_made(project, run_id, limits) {
        return Err(CoreError::UnknownRun {
            run: run_id.to_owned(),
        });
    }
    let (manifest, recipe) = read_record(project, run_id, limits)?;
    // Looked at before the log, too: proving what the log says takes the time of reading the last
    // checkpoint, and a job that ends meanwhile writes its end where nobody reads any more and
    // lets go of the lock. That run was not interrupted.
    let worked_on = run_folder::in_use(project, run_id, limits).unwrap_or(false);
    // The checkpoints before the log: see [`check_checkpoint_folders`].
    let parts = checkpoint_folders(project, run_id, limits, limits.files.max_entries)?;
    let files = file_folders(project, run_id, limits, limits.files.max_entries)?;
    let mut trail = Trail::new(
        manifest.record_fingerprint()?,
        &manifest,
        limits.files.max_entries,
    );
    let (log, finish) = checked_log(project, run_id, recipe.steps, limits, &mut |event| {
        trail.take(event);
        visit(event);
    })?;
    if trail.too_many {
        return Err(damaged(format!(
            "its event log records more than {} segments, more than a run folder may hold \
             folders of checkpoints",
            trail.max_segments
        )));
    }
    match trail.unbound {
        Some(Unbound::Older) => {
            return Err(damaged(
                "its event log was written by an earlier version of EasyLabs, which did not \
                 bind the log to the recipe, graph and data of the run; nothing proves that \
                 the copies in its folder are those it was computed from, so it is neither \
                 continued nor shown as a result. Start the run again"
                    .to_owned(),
            ));
        }
        Some(Unbound::Other) => {
            return Err(damaged(
                "its record (engine, device, profile, limits) or the copies of its recipe, \
                 graph, data or blocks are not those its event log was started with; nothing \
                 of the run counts as a result, and it is not continued"
                    .to_owned(),
            ));
        }
        Some(Unbound::FirstDevice) => {
            return Err(damaged(
                "the first start in its event log names another device than its record; \
                 nothing of the run counts as a result, and it is not continued"
                    .to_owned(),
            ));
        }
        None => {}
    }
    check_checkpoint_folders(run_id, &parts, &trail.segments)?;
    check_file_folders(run_id, &files, &recipe, &trail.segments)?;
    prove_position(project, run_id, &log, limits)?;
    prove_adapter(project, run_id, &recipe, &log, limits)?;
    prove_reference(project, run_id, &recipe, &log, limits)?;
    if let Some(finish) = finish {
        visit(&finish);
    }
    let running = run_folder::in_use(project, run_id, limits)? || worked_on;
    // A held lock alone proves no work on the run: a log that ended says how the run ended.
    let state = match log.status {
        RunStatus::Incomplete if running => RunState::Running,
        RunStatus::Finished => RunState::Finished,
        RunStatus::Failed => RunState::Failed,
        RunStatus::Cancelled => RunState::Cancelled,
        RunStatus::Incomplete => RunState::Interrupted,
    };
    Ok(Assessed {
        manifest,
        recipe,
        log,
        state,
        checkpoint_device: trail.checkpoint_device,
    })
}

/// The step of the checkpoint file `name`: `step<n>.safetensors`, `n` written without
/// leading zeros. Any other name is no checkpoint.
pub(crate) fn named_step(name: &str) -> Option<u64> {
    let digits = name.strip_prefix("step")?.strip_suffix(".safetensors")?;
    let plain = !digits.is_empty()
        && !(digits.len() > 1 && digits.starts_with('0'))
        && digits.bytes().all(|byte| byte.is_ascii_digit());
    plain.then(|| digits.parse().ok()).flatten()
}

/// The number `k` of the folder name `part<k>`, written without leading zeros.
pub(crate) fn part_number(name: &str) -> Option<u64> {
    name.strip_prefix("part")
        .filter(|digits| {
            !digits.is_empty()
                && !digits.starts_with('0')
                && digits.bytes().all(|byte| byte.is_ascii_digit())
        })
        .and_then(|digits| digits.parse().ok())
}

/// The checkpoints one folder `checkpoints/part<k>/` holds: the lowest and the highest step
/// of its files, none for an empty folder.
#[derive(Debug, Clone, Copy)]
struct PartFolder {
    number: u64,
    steps: Option<(u64, u64)>,
}

/// Reads the folder `checkpoints/` of the run: every entry has to be a folder
/// `part<k>/` that holds only checkpoint files `step<n>.safetensors`. Keeps of each folder
/// only the lowest and the highest step, and of at most `max_segments` folders: a log
/// records no more segments, so a folder beyond them is one no segment counts. An error
/// names the first entry that is no checkpoint.
fn checkpoint_folders(
    project: &Path,
    run_id: &str,
    limits: &Limits,
    max_segments: usize,
) -> Result<Vec<PartFolder>, CoreError> {
    let shown = |name: &std::ffi::OsStr| clean_text(&name.to_string_lossy(), false, 256);
    let relative = format!("{}/{CHECKPOINTS_FOLDER}", run_folder(run_id));
    let folder = resolve_in_project(project, &relative, limits.graph.max_text_bytes)?;
    let entries = match fs::read_dir(&folder) {
        Ok(entries) => entries,
        Err(error) if easylabs_ir::nothing_at(&folder, &error) => return Ok(Vec::new()),
        Err(error) => return Err(CoreError::io("reading the folder", &folder, &error)),
    };
    let mut parts = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|error| CoreError::io("reading the folder", &folder, &error))?;
        let name = entry.file_name();
        let inner = entry.path();
        let is_folder = inner.symlink_metadata().is_ok_and(|found| found.is_dir());
        let Some(number) = name.to_str().and_then(part_number).filter(|_| is_folder) else {
            return Err(not_recorded(
                run_id,
                &format!("\"{CHECKPOINTS_FOLDER}/{}\"", shown(&name)),
            ));
        };
        if parts.len() >= max_segments {
            return Err(not_recorded(
                run_id,
                &format!("\"{CHECKPOINTS_FOLDER}/{}\"", shown(&name)),
            ));
        }
        let mut steps: Option<(u64, u64)> = None;
        let files = fs::read_dir(&inner)
            .map_err(|error| CoreError::io("reading the folder", &inner, &error))?;
        for file in files {
            let file = file.map_err(|error| CoreError::io("reading the folder", &inner, &error))?;
            let (file_name, path) = (file.file_name(), file.path());
            let regular = match path.symlink_metadata() {
                Ok(found) => found.is_file(),
                // Somebody frees the space of the run at this moment.
                Err(error) if easylabs_ir::nothing_at(&path, &error) => continue,
                Err(_) => false,
            };
            let Some(step) = file_name.to_str().and_then(named_step).filter(|_| regular) else {
                return Err(not_recorded(
                    run_id,
                    &format!(
                        "\"{CHECKPOINTS_FOLDER}/{}/{}\"",
                        shown(&name),
                        shown(&file_name)
                    ),
                ));
            };
            steps = Some(steps.map_or((step, step), |(low, high)| (low.min(step), high.max(step))));
        }
        parts.push(PartFolder { number, steps });
    }
    Ok(parts)
}

/// Checks the folders of checkpoints read before the log against the segments of the log
/// (see the module): the files of `part<k>/` are checkpoints of steps segment `k` records
/// as done, after the step it started from. The folders were read first: a checkpoint is
/// named only after the log records its step, so every file seen then is of a step the log
/// read afterwards records, also while a job goes on with the run.
fn check_checkpoint_folders(
    run_id: &str,
    parts: &[PartFolder],
    segments: &[Span],
) -> Result<(), CoreError> {
    for part in parts {
        let Some((low, high)) = part.steps else {
            continue;
        };
        let segment = usize::try_from(part.number)
            .ok()
            .and_then(|number| number.checked_sub(1))
            .and_then(|index| segments.get(index));
        let outside = match segment {
            Some(segment) if segment.start < low && high <= segment.last => None,
            Some(segment) if segment.start >= low => Some(low),
            _ => Some(high),
        };
        if let Some(step) = outside {
            return Err(not_recorded(
                run_id,
                &format!(
                    "\"{CHECKPOINTS_FOLDER}/part{}/step{step}.safetensors\"",
                    part.number
                ),
            ));
        }
    }
    Ok(())
}

/// Reads the folder `files/` of the run: every entry has to be a folder `part<k>/` that holds
/// at most the file of a trained adapter and the reference of preference pairs. Returns the
/// number `k` and the kind of each, of at most `max_segments` folders. An error names the first
/// entry that is something else.
fn file_folders(
    project: &Path,
    run_id: &str,
    limits: &Limits,
    max_segments: usize,
) -> Result<Vec<(u64, RunFileKind)>, CoreError> {
    let shown = |name: &std::ffi::OsStr| clean_text(&name.to_string_lossy(), false, 256);
    let relative = format!("{}/{FILES_FOLDER}", run_folder(run_id));
    let folder = resolve_in_project(project, &relative, limits.graph.max_text_bytes)?;
    let entries = match fs::read_dir(&folder) {
        Ok(entries) => entries,
        Err(error) if easylabs_ir::nothing_at(&folder, &error) => return Ok(Vec::new()),
        Err(error) => return Err(CoreError::io("reading the folder", &folder, &error)),
    };
    let known = [RunFileKind::Adapter, RunFileKind::PreferenceReference];
    let mut parts = Vec::new();
    for (folders, entry) in entries.enumerate() {
        let entry = entry.map_err(|error| CoreError::io("reading the folder", &folder, &error))?;
        let name = entry.file_name();
        let inner = entry.path();
        let is_folder = inner.symlink_metadata().is_ok_and(|found| found.is_dir());
        let number = name.to_str().and_then(part_number).filter(|_| is_folder);
        let Some(number) = number.filter(|_| folders < max_segments) else {
            return Err(no_file_of_the_run(
                run_id,
                &format!("\"{FILES_FOLDER}/{}\"", shown(&name)),
            ));
        };
        let files = fs::read_dir(&inner)
            .map_err(|error| CoreError::io("reading the folder", &inner, &error))?;
        for file in files {
            let file = file.map_err(|error| CoreError::io("reading the folder", &inner, &error))?;
            let regular = file
                .path()
                .symlink_metadata()
                .is_ok_and(|found| found.is_file());
            let found = file.file_name();
            let kind = known
                .into_iter()
                .find(|kind| found.to_str() == Some(run_folder::file_name(*kind)));
            let Some(kind) = kind.filter(|_| regular) else {
                return Err(no_file_of_the_run(
                    run_id,
                    &format!("\"{FILES_FOLDER}/{}/{}\"", shown(&name), shown(&found)),
                ));
            };
            parts.push((number, kind));
        }
    }
    Ok(parts)
}

/// Checks the files found under `files/` before the log was read against the recipe and the
/// segments of the log: only a segment that reached the last step of a recipe with an adapter
/// has one, and only a segment that began at step 0 of a recipe on preference pairs has a
/// reference.
fn check_file_folders(
    run_id: &str,
    parts: &[(u64, RunFileKind)],
    recipe: &Recipe,
    segments: &[Span],
) -> Result<(), CoreError> {
    for (part, kind) in parts {
        let segment = usize::try_from(*part)
            .ok()
            .and_then(|number| number.checked_sub(1))
            .and_then(|index| segments.get(index));
        let made = segment.is_some_and(|segment| match kind {
            RunFileKind::Adapter => recipe.adapter.is_some() && segment.last == recipe.steps,
            RunFileKind::PreferenceReference => recipe.preference.is_some() && segment.start == 0,
            RunFileKind::MergedWeights => false,
        });
        if !made {
            let file = run_folder::file_place(*part, *kind);
            return Err(no_file_of_the_run(run_id, &format!("\"{file}\"")));
        }
    }
    Ok(())
}

/// The error for `what`, an entry under `files/` the run `run_id` did not make by its log.
fn no_file_of_the_run(run_id: &str, what: &str) -> CoreError {
    CoreError::RunMismatch {
        run: run_id.to_owned(),
        detail: format!(
            "{what} is neither a trained adapter of a segment that reached the last step by its \
             event log nor a reference of a segment that began at step 0 on preference pairs: \
             the log does not hold the work of the run, so it is neither continued nor shown as \
             a result"
        ),
    }
}

/// The error for `what`, a file under `checkpoints/` that is no checkpoint of a step the
/// log of the run `run_id` records.
fn not_recorded(run_id: &str, what: &str) -> CoreError {
    CoreError::RunMismatch {
        run: run_id.to_owned(),
        detail: format!(
            "{what} is not a checkpoint of a step its event log records: the log does not hold \
             the work of the run, so it is neither continued nor shown as a result"
        ),
    }
}

/// Reads the log of the run `run_id` under the rules of a run of `planned` steps, passes
/// every event to `visit`, and checks what the log says against the folder of the run:
///
/// - The log exists and records the start of the run. A job writes the start of a run to
///   its log before the manifest, so a run with a manifest whose log is missing, empty or
///   damaged in its first line has lost its history; it is damaged, never a run that
///   starts again from step 0. (The only run that never made a step and still continues
///   is one whose log records its start and nothing else: that proves where it stands.)
///
/// A finish is not passed to `visit` but returned: it counts only once the checkpoint it
/// rests on is proven ([`prove_position`]). Nothing follows the finish of a run, so passing
/// it on after that keeps the order of the events.
fn checked_log(
    project: &Path,
    run_id: &str,
    planned: u64,
    limits: &Limits,
    visit: &mut dyn FnMut(&Event),
) -> Result<(LogSummary, Option<Event>), CoreError> {
    let lost = |detail: String| CoreError::RunMismatch {
        run: run_id.to_owned(),
        detail,
    };
    let relative = format!("{}/events.jsonl", run_folder(run_id));
    let path = resolve_in_project(project, &relative, limits.graph.max_text_bytes)?;
    match path.symlink_metadata() {
        Ok(_) => {}
        Err(error) if easylabs_ir::nothing_at(&path, &error) => {
            return Err(lost(
                "the manifest records a run that was started, but its event log is missing"
                    .to_owned(),
            ));
        }
        Err(error) => return Err(CoreError::io("reading the event log", &path, &error)),
    }
    let mut finish = None;
    let log = read_log(
        &path,
        run_id,
        Some(planned),
        limits.files.max_streamed_bytes,
        &mut |event| match event {
            Event::Finished { .. } => finish = Some(event.clone()),
            other => visit(other),
        },
    )?;
    // A job writes the start of a run to its log before the manifest: a log that records no
    // start beside a manifest is not where the run stands, whatever else is in the folder.
    if log.segments == 0 {
        let trace = match trace_of_work(project, run_id, limits) {
            Ok(Some(trace)) => format!("; {trace} is left of the work of the run"),
            Ok(None) | Err(_) => String::new(),
        };
        return Err(lost(format!(
            "the manifest records a run that was started, but its event log records no \
             start{trace}"
        )));
    }
    Ok((log, finish))
}

/// Checks that the last checkpoint the log records is the file it records. For a finished
/// run this is the proof of its finish ([`prove_finish`]); for any other run it is the
/// checkpoint it continues from, so a run whose checkpoint is gone is damaged already in a
/// list.
fn prove_position(
    project: &Path,
    run_id: &str,
    log: &LogSummary,
    limits: &Limits,
) -> Result<(), CoreError> {
    match &log.last_checkpoint {
        _ if log.status == RunStatus::Finished => prove_finish(project, run_id, log, limits),
        Some(record) => {
            checkpoint_ref(project, run_id, record, limits)?.open(limits)?;
            Ok(())
        }
        None => Ok(()),
    }
}

/// What the run `run_id` left of its work, if anything: a file under `checkpoints/` or
/// `files/`, or a torn tail kept beside its log. Names are cleaned for a message.
fn trace_of_work(
    project: &Path,
    run_id: &str,
    limits: &Limits,
) -> Result<Option<String>, CoreError> {
    let folder = run_folder(run_id);
    let read =
        |path: &Path| fs::read_dir(path).map_err(|e| CoreError::io("reading the folder", path, &e));
    let shown = |name: &std::ffi::OsStr| clean_text(&name.to_string_lossy(), false, 256);
    let run_path = resolve_in_project(project, &folder, limits.graph.max_text_bytes)?;
    for entry in read(&run_path)? {
        let entry = entry.map_err(|e| CoreError::io("reading the folder", &run_path, &e))?;
        if entry
            .file_name()
            .to_string_lossy()
            .starts_with("events.torn-")
        {
            return Ok(Some(format!(
                "the torn tail of its log \"{}\"",
                shown(&entry.file_name())
            )));
        }
    }
    for (parent, what) in [
        (CHECKPOINTS_FOLDER, "the checkpoint file"),
        (FILES_FOLDER, "the file"),
    ] {
        let relative = format!("{folder}/{parent}");
        let path = resolve_in_project(project, &relative, limits.graph.max_text_bytes)?;
        let segments = match fs::read_dir(&path) {
            Ok(segments) => segments,
            Err(error) if easylabs_ir::nothing_at(&path, &error) => continue,
            Err(error) => return Err(CoreError::io("reading the folder", &path, &error)),
        };
        for segment in segments {
            let segment = segment.map_err(|e| CoreError::io("reading the folder", &path, &e))?;
            let name = segment.file_name();
            if !segment.file_type().is_ok_and(|kind| kind.is_dir()) {
                return Ok(Some(format!("\"{parent}/{}\"", shown(&name))));
            }
            let inner = segment.path();
            if let Some(file) = read(&inner)?.next() {
                let file = file.map_err(|e| CoreError::io("reading the folder", &inner, &e))?;
                return Ok(Some(format!(
                    "{what} \"{parent}/{}/{}\"",
                    shown(&name),
                    shown(&file.file_name())
                )));
            }
        }
    }
    Ok(None)
}

/// Everything about the run `run_id`; an error if the run is damaged. Whether it can be
/// continued now is judged with the limits of the profile in effect on a machine with
/// `hardware`.
pub(crate) fn detail(
    project: &Project,
    run_id: &str,
    hardware: &Hardware,
) -> Result<RunDetail, CoreError> {
    let assessed = assess(&project.folder, run_id, &project.limits, &mut |_| {})?;
    let mut summary = RunSummary {
        run_id: run_id.to_owned(),
        state: assessed.state,
        created_utc: Some(assessed.manifest.created_utc.clone()),
        steps: Some(assessed.recipe.steps),
        last_step: None,
        last_loss: None,
        checkpoint_step: None,
        segments: 0,
        last_failure: None,
        problem: None,
        resumable: false,
        remote: None,
    };
    fill(&mut summary, &assessed.log);
    summary.remote = match Note::glance(&project.folder, run_id, &project.limits) {
        Ok(note) => note.and_then(|note| note.place(summary.segments)),
        Err(_) => Some(RemotePlace::unknown()),
    };
    let there = matches!(&summary.remote, Some(place) if place.left != Left::Nothing);
    summary.resumable = !there
        && resumable(
            project,
            run_id,
            &assessed.manifest,
            &assessed.recipe,
            assessed.state,
            hardware,
        );
    Ok(RunDetail {
        summary,
        manifest: assessed.manifest,
        recipe: assessed.recipe,
        log: assessed.log,
    })
}

#[cfg(test)]
mod tests {
    use super::{
        PartFolder, RunState, Span, assess, check_checkpoint_folders, checkpoint_folders,
        named_step, part_number,
    };
    use crate::{
        Core, CoreConfig, Project, RunOptions, WorkerProgram, WorkerTimes,
        publish::begin_new_run,
        run_start::prepare_new,
        train_job::{Start, TrainPlan},
    };
    use easylabs_ir::{EngineInfo, Event, Hardware, JsonFile, SCHEMA_VERSION, SafetyProfile};
    use std::{fs, thread, time::Duration};

    /// The state of the run `run_id`, with every event of its log passed to `visit` on the way.
    fn state(project: &Project, run_id: &str, visit: &mut dyn FnMut(&Event)) -> RunState {
        assess(&project.folder, run_id, &project.limits, visit)
            .unwrap()
            .state
    }

    #[test]
    fn a_run_whose_job_ends_while_its_files_are_read_is_not_called_interrupted() {
        let root =
            std::env::temp_dir().join(format!("easylabs-core-run-ends-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let wait = Duration::from_secs(3);
        let core = Core::new(CoreConfig {
            settings: root.join("settings"),
            hardware: Hardware { memory_mib: 16_384 },
            worker: WorkerProgram::new("easylabs-worker-that-does-not-exist"),
            times: WorkerTimes {
                greeting: wait,
                answer: wait,
                silence: wait,
                cancel: wait,
                exit: wait,
            },
        });
        let project = core
            .create_project(&root.join("lab"), "lab", "tiny-bytes")
            .unwrap();
        let recipe = core.load_recipe(&project, "recipes/default.json").unwrap();
        let hardware = &core.config().hardware;
        let options = RunOptions::default();
        let plan = prepare_new(core.trust_store(), hardware, &project, &recipe, options).unwrap();
        // The files of a run whose job has just begun, and its lock.
        let TrainPlan {
            run_path,
            job,
            start,
            mut lock,
            ..
        } = plan;
        let Start::New { mut draft } = start else {
            panic!("a new run does not go on from anything");
        };
        draft.engine = EngineInfo {
            name: "test".to_owned(),
            version: "1".to_owned(),
        };
        draft.device = "cpu".to_owned();
        let started = Event::Started {
            schema_version: SCHEMA_VERSION,
            run_id: job.run_id.clone(),
            step: 0,
            device: draft.device.clone(),
            inputs_sha256: Some(draft.record_fingerprint().unwrap()),
        };
        begin_new_run(
            &run_path.join("manifest.json"),
            &draft.to_json().unwrap(),
            &run_path.join("events.jsonl"),
            &started,
        )
        .unwrap();
        let before = state(&project, &job.run_id, &mut |_| {});
        // The job lets go of the run once its log was opened: what it writes at its end comes
        // too late for this look.
        let meanwhile = state(&project, &job.run_id, &mut |_| drop(lock.take()));
        let after = state(&project, &job.run_id, &mut |_| {});
        fs::remove_dir_all(&root).unwrap();
        assert_eq!(before, RunState::Running);
        assert_eq!(meanwhile, RunState::Running);
        assert_eq!(after, RunState::Interrupted);
    }

    /// Another program frees the space of a run while this one looks at it: a file that is gone
    /// between the list of the folder and the look at the file is no reason to call the run
    /// damaged.
    #[test]
    fn a_checkpoint_that_goes_while_the_folder_is_read_is_passed_over() {
        let root = std::env::temp_dir().join(format!("easylabs-core-goes-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let part = root.join("runs/run-1/checkpoints/part1");
        fs::create_dir_all(&part).unwrap();
        let limits = SafetyProfile::Learning.limits(&Hardware { memory_mib: 16_384 });
        let files: Vec<_> = (1..=30)
            .map(|step| part.join(format!("step{step}.safetensors")))
            .collect();
        let look = || checkpoint_folders(&root, "run-1", &limits, 4).map(|parts| parts.len());
        let mut looks = Vec::new();
        for _ in 0..25 {
            for file in &files {
                fs::write(file, b"weights").unwrap();
            }
            thread::scope(|scope| {
                let removal = scope.spawn(|| {
                    for file in &files {
                        fs::remove_file(file).unwrap();
                    }
                });
                while !removal.is_finished() {
                    looks.push(look());
                }
            });
        }
        fs::remove_dir_all(&root).unwrap();
        for look in looks {
            assert_eq!(look.unwrap(), 1);
        }
    }

    #[test]
    fn a_folder_of_checkpoints_holds_only_steps_its_segment_records_as_done() {
        // A run of two segments: steps 1 to 4, then from the checkpoint of step 4 to 9.
        let segments = [Span { start: 0, last: 4 }, Span { start: 4, last: 9 }];
        let check = |number: u64, low: u64, high: u64| {
            let part = PartFolder {
                number,
                steps: Some((low, high)),
            };
            check_checkpoint_folders("run-1", &[part], &segments)
                .map_err(|error| error.code().to_owned())
        };
        assert_eq!(check(1, 1, 4), Ok(()));
        assert_eq!(check(2, 5, 9), Ok(()));
        // The step a segment continues from is the work of the segment before.
        assert_eq!(check(1, 0, 4).unwrap_err(), "EL-CORE-017");
        assert_eq!(check(2, 4, 9).unwrap_err(), "EL-CORE-017");
        // A step after the last one a segment records.
        assert_eq!(check(1, 1, 5).unwrap_err(), "EL-CORE-017");
        assert_eq!(check(2, 5, 10).unwrap_err(), "EL-CORE-017");
        // A folder no segment counts.
        assert_eq!(check(3, 5, 5).unwrap_err(), "EL-CORE-017");
        assert_eq!(check(0, 1, 1).unwrap_err(), "EL-CORE-017");
        // An empty folder holds no work.
        let empty = PartFolder {
            number: 3,
            steps: None,
        };
        assert!(check_checkpoint_folders("run-1", &[empty], &segments).is_ok());
    }

    #[test]
    fn only_the_names_the_core_gives_checkpoint_files_tell_a_step() {
        assert_eq!(named_step("step10.safetensors"), Some(10));
        assert_eq!(named_step("step0.safetensors"), Some(0));
        for other in [
            "step010.safetensors",
            "step.safetensors",
            "stepx.safetensors",
            "step1.safetensors.bak",
            ".step1.safetensors",
            ".step7.staging.safetensors",
            "..step7.staging.safetensors.123.0.tmp",
            "notes.txt",
            "step18446744073709551616.safetensors",
        ] {
            assert_eq!(named_step(other), None, "{other}");
        }
        assert_eq!(part_number("part12"), Some(12));
        for other in ["part", "part01", "part0x", "parts", "Part1"] {
            assert_eq!(part_number(other), None, "{other}");
        }
    }
}
