//! Starting, continuing and finding again runs that another machine computes.
//!
//! A run is prepared here exactly as one for this computer, with the limits that follow from
//! the memory of the machine that computes it. Then the order and the note about the machine
//! are written, and the job gets the machine instead of a worker.

use crate::{
    AwayError, Core, CoreError, JobEnd, JobHandle, PartKind, PartToSend, Project, RunOptions,
    SegmentOrder, WorkerTimes,
    elsewhere::{
        Elsewhere, Left, Note, WishCell, copy_of, data_of, files_of, places_of,
        refuse_if_seen_there, segment_of, set_note_aside, sized, weights_of,
    },
    job::JobRun,
    own_blocks::{UsedBlock, used_blocks},
    protocol::{ResumeFrom, TrainJob},
    run_folder::{self, STAGING_FOLDER, run_folder},
    run_start::{prepare_new, prepare_resume},
    runs,
    segment_rules::SegmentRules,
    service::never,
    start,
    text::shown,
    train_job::{self, AwayPlan, Seen, Start, Task, TrainPlan},
    worker_rules::text_budget,
};
use easylabs_ir::{
    BlockSource, DatasetManifest, Event, Graph, HeldLock, JsonFile, Limits, Recipe, RunFileKind,
    RunManifest, RunStatus, TrustError, WriteOptions, read_in_project, write_atomic,
};
use std::{
    collections::HashSet,
    fs::{self, File},
    io::{BufRead, BufReader, ErrorKind, Read, Seek, SeekFrom},
    path::Path,
};

/// A file that would go to a machine, for the user to see before anything is sent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PartSize {
    /// What it is.
    pub kind: PartKind,
    /// Its path inside the project, written with `/`.
    pub file: String,
    /// Its size in bytes.
    pub bytes: u64,
}

/// What the user was shown before a start on a machine. Nothing else is sent, and nowhere else.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Agreed {
    /// The files, as [`Core::files_to_send`] or [`Core::files_to_send_again`] listed them.
    pub files: Vec<PartSize>,
    /// The identifier of the connection ([`Elsewhere::connection`]).
    pub connection: String,
}

/// The copy of the recipe in the list of the files of a new run.
const RECIPE_FILE: &str = "recipe.json";

impl Agreed {
    /// Refuses to send `files` to `machine` if they are not the files that were shown, or the
    /// connection is another one. The size of the recipe is not compared: whoever starts a run
    /// hands it over with the start.
    fn check(&self, files: &[PartSize], machine: &dyn Elsewhere) -> Result<(), CoreError> {
        let same_file = |(one, other): (&PartSize, &PartSize)| {
            one.kind == other.kind
                && one.file == other.file
                && (one.bytes == other.bytes || one.file == RECIPE_FILE)
        };
        let same = self.connection == machine.connection()
            && self.files.len() == files.len()
            && self.files.iter().zip(files).all(same_file);
        if same {
            return Ok(());
        }
        Err(self.refused(machine))
    }

    /// Refuses `sent`, the files a prepared segment sends, if one of the dataset is not among
    /// those that were shown: preparing a run takes time.
    fn check_data(&self, sent: &[PartToSend], machine: &dyn Elsewhere) -> Result<(), CoreError> {
        let was_shown = |part: &PartToSend| {
            self.files
                .iter()
                .any(|shown| shown.file == part.file && shown.bytes == part.bytes)
        };
        let all = sent
            .iter()
            .filter(|part| part.kind == PartKind::Data)
            .all(was_shown);
        if all {
            Ok(())
        } else {
            Err(self.refused(machine))
        }
    }

    fn refused(&self, machine: &dyn Elsewhere) -> CoreError {
        AwayError::NotAsShown {
            machine: shown(machine.name()),
        }
        .into()
    }
}

/// A run that was given up on its machine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GivenUp {
    /// The name of the machine; none if the note about it could not be read.
    pub machine: Option<String>,
    /// The name of the folder there that may still hold files of the run. It lies in the working
    /// folder of the machine. If the note could not be read, it is what the names of all folders
    /// of the run begin with, and a `*`.
    pub folder: String,
    /// The step of the last checkpoint that is on this computer: the run can go on from there.
    /// Without one it starts again from its beginning, or is gone if it never began.
    pub checkpoint: Option<u64>,
}

impl Core {
    /// Starts a run of `recipe` in `project` that `machine` computes, as [`Core::start_run`]
    /// does on this computer. Its limits follow from the memory of the machine. `agreed` is what
    /// the user was shown.
    ///
    /// # Errors
    ///
    /// [`AwayError::NotAsShown`] if something else would be sent now, or over another
    /// connection. Nothing was sent then.
    pub fn start_run_on(
        &self,
        project: &Project,
        recipe: &Recipe,
        options: RunOptions,
        machine: Box<dyn Elsewhere>,
        agreed: &Agreed,
    ) -> Result<JobHandle, CoreError> {
        let project = self.open_project(&project.folder)?;
        // A project that is open for reading only is refused for that.
        project.effective.profile().ok_or(TrustError::ReadOnly)?;
        let hardware = machine.hardware();
        let plan = files_for(&project, recipe)
            .and_then(|files| agreed.check(&files, &*machine))
            .and_then(|()| prepare_new(self.trust_store(), &hardware, &project, recipe, options))
            .and_then(|plan| send_away(plan, machine, &self.config().times, agreed))
            .map_err(self.within(&project))?;
        Ok(self.spawn_plan(plan))
    }

    /// Continues the run `run_id` of `project` on `machine`, as [`Core::resume_run`] does on
    /// this computer. `agreed` as for [`Core::start_run_on`].
    pub fn resume_run_on(
        &self,
        project: &Project,
        run_id: &str,
        options: RunOptions,
        machine: Box<dyn Elsewhere>,
        agreed: &Agreed,
    ) -> Result<JobHandle, CoreError> {
        let project = self.open_project(&project.folder)?;
        project.effective.profile().ok_or(TrustError::ReadOnly)?;
        // Before the files are compared: this reason is the one that helps.
        refuse_if_seen_there(&project, run_id).map_err(self.within(&project))?;
        let hardware = machine.hardware();
        let plan = files_again(&project, run_id)
            .and_then(|files| agreed.check(&files, &*machine))
            .and_then(|()| prepare_resume(self.trust_store(), &hardware, &project, run_id, options))
            .and_then(|plan| send_away(plan, machine, &self.config().times, agreed))
            .map_err(self.within(&project))?;
        Ok(self.spawn_plan(plan))
    }

    /// Connects again to the run `run_id` of `project`, which went to `machine` before and may
    /// still be there: the job goes on with it where the log ends. If the run is over, the job
    /// removes what is left of it on the machine.
    ///
    /// # Errors
    ///
    /// [`AwayError::NotAway`] if nothing of the run is on another machine, and the errors of
    /// [`Core::check_connection`].
    pub fn reconnect_run(
        &self,
        project: &Project,
        run_id: &str,
        machine: Box<dyn Elsewhere>,
    ) -> Result<JobHandle, CoreError> {
        self.connect_again(project, run_id, machine, false)
    }

    /// Connects again as [`Core::reconnect_run`] does, for a user who says that `machine` is the
    /// one the run was sent to although it has another connection now. The folder of the run has
    /// to prove that: the job looks for it before anything else. If it is there, the run is noted
    /// with the new connection. If it is not, the job fails and nothing changes, here or there.
    ///
    /// # Errors
    ///
    /// As [`Core::reconnect_run`], [`AwayError::OtherConnection`] aside.
    pub fn reconnect_run_same_machine(
        &self,
        project: &Project,
        run_id: &str,
        machine: Box<dyn Elsewhere>,
    ) -> Result<JobHandle, CoreError> {
        self.connect_again(project, run_id, machine, true)
    }

    fn connect_again(
        &self,
        project: &Project,
        run_id: &str,
        machine: Box<dyn Elsewhere>,
        same_machine: bool,
    ) -> Result<JobHandle, CoreError> {
        let project = self.open_project(&project.folder)?;
        let rejoined = prepare_rejoin(&project, run_id, machine, same_machine);
        match rejoined.map_err(self.within(&project))? {
            Rejoined::GoesOn(plan) => Ok(self.spawn_plan(*plan)),
            Rejoined::Over { plan, lock, unmade } => {
                let run_path = run_folder::existing(&project.folder, run_id, &project.limits)?;
                let run = JobRun {
                    run_id: run_id.to_owned(),
                    steps: 0,
                    recorded_device: None,
                    log: run_path.join("events.jsonl"),
                    machine: Some(shown(plan.machine.name())),
                };
                let wish = plan.wish.clone();
                let handle = self.run_job(run, move |inputs, readers, feed| {
                    let end = train_job::clear(*plan, &run_path, &inputs, readers, feed);
                    // Windows removes no folder with an open file in it.
                    drop(lock);
                    if unmade && matches!(end, JobEnd::Finished) {
                        let _ = fs::remove_dir_all(&run_path);
                    }
                    end
                });
                self.keep_wish(&handle, Some(wish));
                Ok(handle)
            }
        }
    }

    /// Gives the run `run_id` of `project` up on its machine: from then on it counts as being
    /// here alone and can go on from its last fetched checkpoint. Connects to nothing. Whatever
    /// is on the machine stays there, and the run may still compute; everything that was not
    /// fetched is lost for this project. A run that never began is removed. If the note about the
    /// machine cannot be read, nothing is removed, and the note is kept under another name.
    ///
    /// # Errors
    ///
    /// [`AwayError::NotAway`] if nothing of the run is on another machine, and an error if a job
    /// works with the run.
    pub fn give_up_run(&self, project: &Project, run_id: &str) -> Result<GivenUp, CoreError> {
        let (project, _) = self.writable(project)?;
        give_up(&project, run_id).map_err(self.within(&project))
    }

    /// The name of the machine the run `run_id` of `project` is on, if something of it may
    /// still be there.
    ///
    /// # Errors
    ///
    /// [`AwayError::NoteUnreadable`] if the note about the machine cannot be read.
    pub fn machine_of(&self, project: &Project, run_id: &str) -> Result<Option<String>, CoreError> {
        let note = self.note_of(project, run_id)?;
        let there = note.filter(|note| note.left != Left::Nothing);
        Ok(there.map(|note| note.machine))
    }

    /// The note about the machine of the run `run_id` of `project`, if it has one.
    fn note_of(&self, project: &Project, run_id: &str) -> Result<Option<Note>, CoreError> {
        Note::read(&project.folder, run_id, &project.limits)
            .map_err(CoreError::from)
            .map_err(self.within(project))
    }

    /// Whether the run `run_id` of `project` can be reached through the machine `machine` over
    /// the connection with the identifier `connection` ([`Elsewhere::connection`]). Asks nothing
    /// of the machine; [`Core::reconnect_run`] asks this too before it connects.
    ///
    /// # Errors
    ///
    /// [`AwayError::OtherMachine`] if the run is on another machine, and
    /// [`AwayError::OtherConnection`] if the machine has another address, port, account or folder
    /// now than when the run was sent there. What is found there then says nothing about the run,
    /// unless the user knows that it is the same machine ([`Core::reconnect_run_same_machine`]).
    /// [`AwayError::NoteUnreadable`] if nobody can read where the run was sent.
    pub fn check_connection(
        &self,
        project: &Project,
        run_id: &str,
        machine: &str,
        connection: &str,
    ) -> Result<(), CoreError> {
        self.note_of(project, run_id)?
            .map_or(Ok(()), |note| {
                note.refuse_other_way(run_id, machine, connection)
            })
            .map_err(CoreError::from)
    }

    /// Everything of `project` that would go to another machine for a new run of `recipe`, the
    /// worker program aside. Nothing is written or sent.
    pub fn files_to_send(
        &self,
        project: &Project,
        recipe: &Recipe,
    ) -> Result<Vec<PartSize>, CoreError> {
        files_for(project, recipe).map_err(self.within(project))
    }

    /// Everything of the run `run_id` of `project` that would go to another machine to continue
    /// it there, as [`Core::files_to_send`].
    ///
    /// # Errors
    ///
    /// [`AwayError::StillThere`] and [`AwayError::FilesThere`] if something of the run may still
    /// be on a machine, and [`AwayError::NoteUnreadable`] if nobody can read whether that is so:
    /// it does not go on before someone connected to it or gave it up there.
    pub fn files_to_send_again(
        &self,
        project: &Project,
        run_id: &str,
    ) -> Result<Vec<PartSize>, CoreError> {
        // A run of which nothing came back yet has no record here. It is not unknown for that.
        refuse_if_seen_there(project, run_id)
            .and_then(|()| files_again(project, run_id))
            .map_err(self.within(project))
    }
}

fn give_up(project: &Project, run_id: &str) -> Result<GivenUp, CoreError> {
    let (root, reading) = (&project.folder, &project.limits);
    let run_path = run_folder::existing(root, run_id, reading)?;
    let lock = run_folder::lock(root, run_id, reading)?;
    let last_checkpoint = || {
        runs::assess(root, run_id, reading, &mut |_| {})
            .ok()
            .and_then(|assessed| assessed.log.last_checkpoint.map(|record| record.step))
    };
    let mut note = match Note::read(root, run_id, reading) {
        Ok(Some(note)) if note.left != Left::Nothing => note,
        Ok(_) => {
            return Err(AwayError::NotAway {
                run: run_id.to_owned(),
            }
            .into());
        }
        // Another version of the program may be able to read it, so nothing is removed.
        Err(_) => {
            set_note_aside(&run_path)?;
            return Ok(GivenUp {
                machine: None,
                folder: format!("{}*", places_of(run_id)),
                checkpoint: last_checkpoint(),
            });
        }
    };
    let mut given_up = GivenUp {
        machine: Some(shown(&note.machine)),
        folder: note.place.clone(),
        checkpoint: None,
    };
    if runs::never_made(root, run_id, reading) {
        // Windows removes no folder with an open file in it.
        drop(lock);
        fs::remove_dir_all(&run_path)
            .map_err(|error| CoreError::io("removing", &run_path, &error))?;
        return Ok(given_up);
    }
    given_up.checkpoint = last_checkpoint();
    note.left = Left::Nothing;
    note.write(&run_path)?;
    // Files that were being fetched. They have no name in the run yet, and the next segment
    // makes the folder new.
    let _ = fs::remove_dir_all(run_path.join(STAGING_FOLDER));
    Ok(given_up)
}

/// The bytes `length` as a size.
fn size(length: usize) -> u64 {
    u64::try_from(length).unwrap_or(u64::MAX)
}

fn files_for(project: &Project, recipe: &Recipe) -> Result<Vec<PartSize>, CoreError> {
    let (root, limits) = (&project.folder, &project.limits);
    let read = |file: &str| {
        read_in_project(
            root,
            file,
            limits.graph.max_text_bytes,
            crate::project_write::json_bytes(limits),
        )
    };
    let run = |file: &str, bytes: usize| PartSize {
        kind: PartKind::Run,
        file: file.to_owned(),
        bytes: size(bytes),
    };
    let graph_bytes = read(&recipe.graph)?;
    let graph = Graph::from_json(&graph_bytes)?;
    let dataset_bytes = read(&recipe.data)?;
    let dataset = DatasetManifest::from_json(&dataset_bytes)?;
    let mut parts = vec![
        run(RECIPE_FILE, recipe.to_json()?.len()),
        run(&recipe.graph, graph_bytes.len()),
        run(&recipe.data, dataset_bytes.len()),
    ];
    let used = used_blocks(root, &graph, Some(recipe), limits)?;
    for (file, bytes) in used.iter().flat_map(|block| &block.copies) {
        parts.push(run(file, bytes.len()));
    }
    let sources: Vec<BlockSource> = used.iter().map(UsedBlock::record).collect();
    let mut wanted: Vec<(PartKind, String)> = data_of(&dataset).collect();
    let found = start::find(project, recipe, &graph, &sources, &never)?;
    wanted.extend(found.iter().flat_map(|found| weights_of(&found.job)));
    parts.extend(sized(root, wanted, limits)?.into_iter().map(size_only));
    Ok(parts)
}

fn files_again(project: &Project, run_id: &str) -> Result<Vec<PartSize>, CoreError> {
    let (root, reading) = (&project.folder, &project.limits);
    let assessed = runs::assess(root, run_id, reading, &mut |_| {})?;
    let manifest = &assessed.manifest;
    let resume = resume_of(&assessed.log);
    // A run without a checkpoint begins once more with the weights it started from, and one
    // that trains the whole model on preference pairs needs them always.
    let whole_model_on_pairs =
        assessed.recipe.preference.is_some() && assessed.recipe.adapter.is_none();
    let start = if resume.is_none() || whole_model_on_pairs {
        start::find_again(project, run_id, manifest)?
    } else {
        None
    };
    let job = TrainJob {
        resume,
        start,
        ..job_of(root, manifest)
    };
    let blocks = block_files(&run_folder::existing(root, run_id, reading)?)?;
    let parts = files_of(root, &job, &blocks)?;
    Ok(parts.into_iter().map(size_only).collect())
}

fn size_only(part: crate::PartToSend) -> PartSize {
    PartSize {
        kind: part.kind,
        file: part.file,
        bytes: part.bytes,
    }
}

/// What a segment continues from, by the log of its run.
fn resume_of(log: &crate::LogSummary) -> Option<ResumeFrom> {
    log.last_checkpoint.as_ref().map(|record| ResumeFrom {
        step: record.step,
        file: record.file.clone(),
        sha256: record.sha256.clone(),
        loss: record.loss,
        reference: log.reference.clone(),
    })
}

/// The order for the run of `manifest` in `project`, without what it continues from and starts
/// with.
fn job_of(project: &Path, manifest: &RunManifest) -> TrainJob {
    TrainJob {
        project: project.to_path_buf(),
        run_folder: run_folder(&manifest.run_id),
        run_id: manifest.run_id.clone(),
        recipe_sha256: manifest.recipe_sha256.clone(),
        graph_sha256: manifest.graph_sha256.clone(),
        dataset_sha256: manifest.dataset_sha256.clone(),
        // The machine has its order already; the sources of the blocks are not needed again.
        blocks: Vec::new(),
        limits: manifest.limits,
        staging_folder: STAGING_FOLDER.to_owned(),
        resume: None,
        start: None,
        stop_after: None,
    }
}

/// The copies of the blocks in the run folder `run_path`, relative to it.
fn block_files(run_path: &Path) -> Result<Vec<String>, CoreError> {
    let folder = run_path.join("blocks");
    let entries = match fs::read_dir(&folder) {
        Ok(entries) => entries,
        Err(error) if easylabs_ir::nothing_at(&folder, &error) => return Ok(Vec::new()),
        Err(error) => return Err(CoreError::io("reading the folder", &folder, &error)),
    };
    let mut files = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|error| CoreError::io("reading the folder", &folder, &error))?;
        let file = entry.file_type().is_ok_and(|kind| kind.is_file());
        // The core made every one of them itself, under a name that is plain text.
        if file && let Some(name) = entry.file_name().to_str() {
            files.push(format!("blocks/{name}"));
        }
    }
    files.sort();
    Ok(files)
}

/// Turns `plan`, a run prepared for a worker of this computer, into one that `machine`
/// computes. If that fails, what the preparation made for the segment is removed again.
fn send_away(
    mut plan: TrainPlan,
    machine: Box<dyn Elsewhere>,
    times: &WorkerTimes,
    agreed: &Agreed,
) -> Result<TrainPlan, CoreError> {
    let prepared = (|| -> Result<_, CoreError> {
        let blocks = block_files(&plan.run_path)?;
        let files = files_of(&plan.project, &plan.job, &blocks)?;
        agreed.check_data(&files, &*machine)?;
        let run_id = &plan.job.run_id;
        let draft = match &plan.start {
            Start::New { draft } => Some(&**draft),
            Start::Resume { .. } => None,
        };
        let note = Note::new(&*machine, run_id, plan.segment, draft);
        let limits = &plan.limits;
        let segment = segment_of(&note, &plan.project, run_id, &plan.run_path, files, limits)?;
        // A try before this one can have left its copy, of another folder on the machine.
        match fs::remove_file(&segment.events_copy) {
            Err(error) if !easylabs_ir::nothing_at(&segment.events_copy, &error) => {
                return Err(CoreError::io("removing", &segment.events_copy, &error));
            }
            _ => {}
        }
        let order = SegmentOrder::new(&plan.job, times).to_json()?;
        write_atomic(&segment.order, &order, WriteOptions { overwrite: true })?;
        // Last, and before anything is sent: from here on the run may be on the machine.
        note.write(&plan.run_path)?;
        Ok((segment, note))
    })();
    match prepared {
        Ok((segment, note)) => {
            plan.away = Some(AwayPlan {
                machine,
                segment,
                note,
                unproven: false,
                task: Task::Compute,
                wish: WishCell::new(),
            });
            Ok(plan)
        }
        Err(error) => {
            match plan.start {
                Start::New { .. } => {
                    plan.lock = None;
                    let _ = fs::remove_dir_all(&plan.run_path);
                }
                Start::Resume { .. } => {
                    let _ = fs::remove_dir_all(plan.run_path.join(&plan.job.staging_folder));
                }
            }
            Err(error)
        }
    }
}

/// What to do with a run that went to a machine before.
enum Rejoined {
    /// It goes on: its job.
    GoesOn(Box<TrainPlan>),
    /// It is over; what is left on the machine goes.
    Over {
        plan: Box<AwayPlan>,
        lock: HeldLock,
        /// Whether the run never began, so that its folder here goes too.
        unmade: bool,
    },
}

/// Follows the events of a log and keeps what the segment that is on a machine needs.
struct Follower<'a> {
    run_id: &'a str,
    text_budget: usize,
    /// The step of the last checkpoint and its loss.
    kept: Option<(u64, Option<f64>)>,
    loss: Option<(u64, f64)>,
    /// The last event of the last segment that does not end it, and the rules after it.
    segment: Option<(Event, SegmentRules)>,
    /// The checksums of the files the last segment has in the log.
    files: HashSet<String>,
}

impl Follower<'_> {
    fn take(&mut self, event: &Event) {
        match event {
            Event::Started { step, .. } => {
                let resume = self
                    .kept
                    .filter(|(kept, _)| *step > 0 && kept == step)
                    .or((*step > 0).then_some((*step, None)));
                // The planned steps are known once the log is read.
                let rules = SegmentRules::new(self.run_id, u64::MAX, resume, self.text_budget);
                self.segment = Some((event.clone(), rules));
                self.files.clear();
            }
            Event::Step { step, loss, .. } => self.loss = Some((*step, *loss)),
            Event::Checkpoint { step, sha256, .. } => {
                let loss = self.loss.filter(|(at, _)| at == step);
                self.kept = Some((*step, loss.map(|(_, loss)| loss)));
                self.files.insert(sha256.clone());
            }
            Event::File { sha256, .. } => {
                self.files.insert(sha256.clone());
            }
            _ => {}
        }
        // An end is no event to go on from: the core may have written it itself.
        if let Some((last, rules)) = &mut self.segment
            && !event.is_final()
        {
            *last = event.clone();
            rules.accept(event);
        }
    }
}

/// Whether the copy `copy` of the events of a machine holds the end of the run there, and
/// `files`, the checksums in the log, every file it names. Then nothing on the machine is
/// missing here.
fn has_everything(copy: &Path, files: &HashSet<String>) -> bool {
    let Ok(file) = File::open(copy) else {
        return false;
    };
    let mut ended = false;
    for line in BufReader::new(file).lines() {
        let Some(event) = line.ok().and_then(|line| Event::from_line(&line).ok()) else {
            return false;
        };
        if let Event::Checkpoint { sha256, .. } | Event::File { sha256, .. } = &event
            && !files.contains(sha256)
        {
            return false;
        }
        ended = event.is_final();
    }
    ended
}

/// The most bytes of the last line of a log this program wrote: a failure with its message.
const LAST_LINE_BYTES: u64 = 1024 * 1024;

/// Where the last of the whole lines of the log `path` begins, which end at `valid_bytes`.
fn start_of_last_line(path: &Path, valid_bytes: u64) -> Result<u64, CoreError> {
    let failed = |error: std::io::Error| CoreError::io("reading the end of", path, &error);
    let from = valid_bytes.saturating_sub(LAST_LINE_BYTES);
    let mut file = File::open(path).map_err(failed)?;
    file.seek(SeekFrom::Start(from)).map_err(failed)?;
    let mut bytes = Vec::new();
    file.take(valid_bytes - from)
        .read_to_end(&mut bytes)
        .map_err(failed)?;
    // The line break of the last line itself.
    bytes.pop();
    match bytes.iter().rposition(|byte| *byte == b'\n') {
        Some(place) => Ok(from + size(place) + 1),
        None if from == 0 => Ok(0),
        None => Err(failed(ErrorKind::InvalidData.into())),
    }
}

/// Prepares the job that connects to the run `run_id` of `project` on `machine` again.
/// `same_machine` says that the user takes `machine` for the one the run was sent to, whatever
/// its connection is now. Until the folder of the run has proved that, nothing is written.
fn prepare_rejoin(
    project: &Project,
    run_id: &str,
    machine: Box<dyn Elsewhere>,
    same_machine: bool,
) -> Result<Rejoined, CoreError> {
    project.effective.profile().ok_or(TrustError::ReadOnly)?;
    let (root, reading) = (&project.folder, &project.limits);
    let run_path = run_folder::existing(root, run_id, reading)?;
    let lock = run_folder::lock(root, run_id, reading)?;
    let not_away = || AwayError::NotAway {
        run: run_id.to_owned(),
    };
    let mut note = Note::read(root, run_id, reading)?
        .filter(|note| note.left != Left::Nothing)
        .ok_or_else(not_away)?;
    let way = note.refuse_other_way(run_id, machine.name(), machine.connection());
    let unproven = same_machine && matches!(way, Err(AwayError::OtherConnection { .. }));
    if unproven {
        note.connection = machine.connection().to_owned();
    } else {
        way?;
    }
    let away = |machine, note: Note, seen: Option<Seen>| -> Result<AwayPlan, CoreError> {
        let segment = segment_of(&note, root, run_id, &run_path, Vec::new(), reading)?;
        Ok(AwayPlan {
            machine,
            segment,
            note,
            unproven,
            task: Task::Rejoin(seen.map(Box::new)),
            wish: WishCell::new(),
        })
    };
    // Files that nothing computes with, of a segment that reported nothing.
    let only_files = |note: &Note| {
        note.left == Left::Files
            && !fs::metadata(copy_of(note, &run_path)).is_ok_and(|meta| meta.len() > 0)
    };
    // While the machine is connected to, the copy of its events may go and be read once more.
    // A crash in between must not leave a note that says there is nothing to fetch. The note of
    // an unproven machine is written once that is proven.
    let goes_on = |mut note: Note| -> Result<Note, CoreError> {
        if note.left != Left::Run {
            note.left = Left::Run;
            if !unproven {
                note.write(&run_path)?;
            }
        }
        Ok(note)
    };
    if runs::never_made(root, run_id, reading) {
        if only_files(&note) {
            return Ok(Rejoined::Over {
                plan: Box::new(away(machine, note, None)?),
                lock,
                unmade: true,
            });
        }
        let draft = note.draft.clone().ok_or_else(not_away)?;
        let recipe = recipe_of(root, &draft, reading)?;
        let note = goes_on(note)?;
        return Ok(Rejoined::GoesOn(Box::new(TrainPlan {
            job: job_of(root, &draft),
            segment: 1,
            steps: recipe.steps,
            adapter: recipe.adapter.is_some(),
            pairs: recipe.preference.is_some(),
            limits: draft.limits,
            start: Start::New { draft },
            lock: Some(lock),
            left_over: Vec::new(),
            away: Some(away(machine, note, None)?),
            project: root.clone(),
            run_path,
        })));
    }
    let mut follower = Follower {
        run_id,
        text_budget: text_budget(reading),
        kept: None,
        loss: None,
        segment: None,
        files: HashSet::new(),
    };
    let assessed = runs::assess(root, run_id, reading, &mut |event| follower.take(event))?;
    let (manifest, recipe, log) = (assessed.manifest, assessed.recipe, assessed.log);
    let begun = log.segments == note.segment;
    // The segment on the machine is over and everything of it is here, or it is not the next one
    // any more: nothing of it is wanted. One that has not begun yet follows the last end of the
    // run. After an end that something on this computer caused, the machine may have more.
    let ended = matches!(log.status, RunStatus::Failed | RunStatus::Cancelled);
    let wanted = if begun {
        log.status == RunStatus::Incomplete
            || (ended && !has_everything(&copy_of(&note, &run_path), &follower.files))
    } else {
        note.segment == log.segments.saturating_add(1)
            && log.status != RunStatus::Finished
            && !only_files(&note)
    };
    if !wanted {
        return Ok(Rejoined::Over {
            plan: Box::new(away(machine, note, None)?),
            lock,
            unmade: false,
        });
    }
    let valid_bytes = if begun && ended {
        start_of_last_line(&run_path.join("events.jsonl"), log.valid_bytes)?
    } else {
        log.valid_bytes
    };
    let (adapter, pairs) = (recipe.adapter.is_some(), recipe.preference.is_some());
    let resume = resume_of(&log);
    let checkpoint = resume
        .as_ref()
        .map(|resume| (resume.file.clone(), resume.sha256.clone()));
    let seen = follower
        .segment
        .filter(|_| begun)
        .map(|(last, rules)| Seen {
            last,
            rules: rules
                .with_steps(recipe.steps)
                .with_adapter(adapter)
                .with_pairs(pairs),
            last_checkpoint: checkpoint,
            adapter: log
                .adapter
                .as_ref()
                .filter(|record| record.kind == RunFileKind::Adapter)
                .map(|record| (record.file.clone(), record.sha256.clone())),
            valid_bytes,
        });
    let segment = note.segment;
    let note = goes_on(note)?;
    Ok(Rejoined::GoesOn(Box::new(TrainPlan {
        job: TrainJob {
            resume,
            ..job_of(root, &manifest)
        },
        segment,
        steps: recipe.steps,
        adapter,
        pairs,
        limits: manifest.limits,
        start: Start::Resume {
            device: assessed
                .checkpoint_device
                .unwrap_or_else(|| manifest.device.clone()),
            // The segment was started with the answer of the user to that.
            allow_other_device: true,
            manifest: Box::new(manifest),
            valid_bytes: log.valid_bytes,
        },
        lock: Some(lock),
        left_over: Vec::new(),
        away: Some(away(machine, note, seen)?),
        project: root.clone(),
        run_path,
    })))
}

/// The copy of the recipe of a run that has only the draft of its manifest.
fn recipe_of(project: &Path, draft: &RunManifest, limits: &Limits) -> Result<Recipe, CoreError> {
    let recipe = Recipe::from_json(&read_in_project(
        project,
        &format!("{}/recipe.json", run_folder(&draft.run_id)),
        limits.graph.max_text_bytes,
        crate::project_write::json_bytes(limits),
    )?)?;
    recipe.check(&draft.limits)?;
    if recipe.fingerprint()? != draft.recipe_sha256 {
        return Err(CoreError::RunMismatch {
            run: draft.run_id.clone(),
            detail: "the copy recipe.json has another fingerprint than recorded".to_owned(),
        });
    }
    Ok(recipe)
}
