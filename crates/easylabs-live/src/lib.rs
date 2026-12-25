//! The gateway of the window to the real core.
//!
//! [`LiveCore`] implements the trait [`Core`] of the workbench with [`easylabs_core::Core`],
//! which keeps the project folders and starts the worker process that computes. Every
//! method opens the project folder again, so the window always sees what is on disk, and
//! every failure keeps the stable code of the core. Each job of the core gets one thread
//! that passes its events on to the feed of the window and keeps the list of the jobs that
//! still run ([`Core::active_jobs`]), so that closing the window can stop them in order.

mod agents;
mod convert;
mod dataset_removal;
mod evaluate;
mod export;
mod hold_out;
mod jobs;
mod left;
mod lora;
mod machines;
mod media;
mod old_project;
mod preference;
mod program;
mod run_removal;
mod seed_groups;
mod shown;
mod start;
mod texts;
mod try_out;
mod unusable;

pub use crate::program::{TIMES, WORKER_VARIABLE, program_config};
use crate::{
    convert::{
        block_info, changed_input, dataset_failure, dataset_info, difference, failure, graph_check,
        project_info, run_summary, shown_event,
    },
    jobs::{JobBoard, follow},
    left::LeftBoard,
    shown::Shown,
};
use easylabs_api::{CommandSpec, DeviceInfo};
use easylabs_core::{
    BlockRequest, CoreConfig, CoreError, GraphWrite, LogSummary, Project, ProjectRequest,
    RUNS_FOLDER, RunOptions,
};
use easylabs_graph_model::GraphLayout;
use easylabs_ir::{BlockId, Event, Graph, Recipe, SafetyProfile};
use easylabs_workbench::{
    ActiveJob, AgentRelease, AgentsInfo, AgreedStart, BlockInfo, BlockMade, ChangedInput, Core,
    CoreFailure, DatasetAdded, DatasetInfo, DatasetPreview, DatasetUse, EvaluationChoice,
    EvaluationInfo, ExportChoice, ExportInfo, GraphBase, GraphCheck, GraphFile, GraphSaved,
    HoldOut, JobId, JobKind, JobTicket, LayoutFile, LeftBehind, MachineConnection, MachineInfo,
    MediaCheckInfo, MediaChoice, MediaDatasets, MediaDescription, MediaFolder, MediaImportInfo,
    ModelInfo, ModelOffer, NewBlock, NewFolder, NewProject, NoProject, OldProject, OldProjectTaken,
    PreferenceInfo, ProjectInfo, RecipeCheck, RunDetail, RunId, RunLog, RunRemoval, RunSummary,
    RunUse, SeedGroupId, SeedGroupInfo, SeedGroupRun, SentFile, SpareCheckpoints, StartChoice,
    TaskContext, TemplateInfo, TryOutModel, TryOutRequest, UnusableDatasets, VariantDifference,
    VariantInfo, WbError,
};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

/// The real core behind the window.
#[derive(Debug)]
pub struct LiveCore {
    core: easylabs_core::Core,
    board: Arc<JobBoard>,
    /// The temporary files no call or job could remove, until the window asks.
    left: Arc<LeftBoard>,
    /// How a message names the folders of the program and of the user.
    shown: Shown,
}

impl LiveCore {
    /// A gateway to a core with `config`.
    pub fn new(config: CoreConfig) -> Self {
        let core = easylabs_core::Core::new(config);
        Self {
            shown: Shown::of_core(&core),
            core,
            board: Arc::new(JobBoard::default()),
            left: Arc::default(),
        }
    }

    /// How a message about the project in `folder` is shown: paths inside it relative to
    /// it.
    fn inside(&self, folder: &Path) -> Shown {
        self.shown.with(folder, ".")
    }

    /// The failure of the window for `error` with the project in `folder`.
    fn fail(&self, error: &CoreError, folder: &Path) -> CoreFailure {
        failure(error, &self.inside(folder))
    }

    /// The failure of the window for `error` with `folder`, which the user chose and which
    /// is no project yet: named by its last part only.
    fn fail_outside(&self, error: &CoreError, folder: &Path) -> CoreFailure {
        let last = shown::last_part(folder);
        let shown = self
            .shown
            .with(folder, &last)
            .with_written(&self.core.given(folder), &last);
        failure(error, &shown)
    }

    /// The core itself.
    pub fn core(&self) -> &easylabs_core::Core {
        &self.core
    }

    /// Starts a run with `options` of the core, for example one that stops by itself after
    /// a number of steps ([`RunOptions::stop_after`]).
    pub fn start_run_with(
        &self,
        project: &ProjectInfo,
        recipe: &Recipe,
        options: RunOptions,
    ) -> Result<JobTicket, CoreFailure> {
        let opened = self.open(&project.folder)?;
        let handle = self
            .core
            .start_run(&opened, recipe, options)
            .map_err(|error| self.fail(&error, &opened.folder))?;
        Ok(follow(
            handle,
            JobKind::Run,
            &self.board,
            &self.left,
            self.inside(&opened.folder),
        ))
    }

    /// Continues a run with `options` of the core.
    pub fn resume_run_with(
        &self,
        project: &ProjectInfo,
        run: &RunId,
        options: RunOptions,
    ) -> Result<JobTicket, CoreFailure> {
        let opened = self.open(&project.folder)?;
        let handle = self
            .core
            .resume_run(&opened, run.as_str(), options)
            .map_err(|error| self.fail(&error, &opened.folder))?;
        Ok(follow(
            handle,
            JobKind::Run,
            &self.board,
            &self.left,
            self.inside(&opened.folder),
        ))
    }

    /// Hands a job of the core on a run of the project in `folder` to the window.
    pub(crate) fn follow_run(&self, handle: easylabs_core::JobHandle, folder: &Path) -> JobTicket {
        let shown = self.inside(folder);
        follow(handle, JobKind::Run, &self.board, &self.left, shown)
    }

    fn open(&self, folder: &Path) -> Result<Project, CoreFailure> {
        self.core
            .open_project(folder)
            .map_err(|error| self.fail_outside(&error, folder))
    }

    /// Opens the project in `folder` for `task`: a task cancelled before fails at once, and
    /// a cancel ends the wait for the lock of the settings.
    fn open_for(&self, folder: &Path, task: &TaskContext) -> Result<Project, CoreFailure> {
        if task.is_cancelled() {
            return Err(WbError::Cancelled.into());
        }
        self.core
            .open_project_cancellable(folder, &|| task.is_cancelled())
            .map_err(|error| unless_cancelled(task, self.fail_outside(&error, folder)))
    }

    /// The runs of the opened project, or only those `among` them; stops between two runs when
    /// `cancelled` says yes.
    fn runs_of(
        &self,
        opened: &Project,
        among: Option<&BTreeSet<RunId>>,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<Vec<RunSummary>, CoreFailure> {
        let runs = match among {
            None => self.core.runs_until(opened, cancelled),
            Some(among) => {
                let names = among.iter().map(RunId::to_string).collect();
                self.core.runs_among(opened, &names, cancelled)
            }
        };
        let runs = runs.map_err(|error| self.fail(&error, &opened.folder))?;
        let shown = self.inside(&opened.folder);
        let mut summaries = Vec::with_capacity(runs.len());
        for run in &runs {
            if cancelled() {
                return Err(WbError::Cancelled.into());
            }
            let recipe = format!("{RUNS_FOLDER}/{}/recipe.json", run.run_id);
            let recipe = self.core.load_recipe(opened, &recipe).ok();
            let seed = recipe.as_ref().map(|recipe| recipe.seed);
            let graph = recipe.map(|recipe| recipe.graph);
            summaries.push(run_summary(run, graph, seed, &shown));
        }
        Ok(summaries)
    }

    /// The runs of `project` as [`Self::runs_of`] lists them, for a task that can be cancelled.
    fn runs_until_cancelled(
        &self,
        project: &ProjectInfo,
        among: Option<&BTreeSet<RunId>>,
        task: &TaskContext,
    ) -> Result<Vec<RunSummary>, CoreFailure> {
        let opened = self.open_for(&project.folder, task)?;
        let runs = self.runs_of(&opened, among, &|| task.is_cancelled());
        if task.is_cancelled() {
            return Err(WbError::Cancelled.into());
        }
        runs
    }

    /// Everything about the run `run` of the opened project: what its log says, read as it
    /// streams by; none of its events is kept.
    fn detail_of(&self, opened: &Project, run: &RunId) -> Result<RunDetail, CoreFailure> {
        let detail = self
            .core
            .run_detail(opened, run.as_str())
            .map_err(|error| self.fail(&error, &opened.folder))?;
        Ok(RunDetail {
            run: run.clone(),
            manifest: detail.manifest,
            recipe: detail.recipe,
            log: run_log(&detail.log),
        })
    }

    fn info(&self, project: &Project) -> ProjectInfo {
        project_info(project, &self.core.config().hardware)
    }
}

/// `failure`, or [`WbError::Cancelled`] if `task` was cancelled: a call that was cancelled
/// fails because of that, whatever the core says of the order it ended.
fn unless_cancelled(task: &TaskContext, failure: CoreFailure) -> CoreFailure {
    if task.is_cancelled() {
        WbError::Cancelled.into()
    } else {
        failure
    }
}

/// What the log of a run says, as the window sees it.
fn run_log(log: &LogSummary) -> RunLog {
    RunLog {
        status: log.status,
        segments: log.segments,
        events: log.lines,
        last_step: log.last_step,
        last_loss: log.last_loss.map(|(_, loss)| loss),
        checkpoint_step: log.last_checkpoint.as_ref().map(|record| record.step),
        torn_tail: log.torn_tail,
    }
}

impl Core for LiveCore {
    fn templates(&self) -> Result<Vec<TemplateInfo>, CoreFailure> {
        let templates = self
            .core
            .templates()
            .map_err(|error| failure(&error, &self.shown))?;
        Ok(templates.iter().map(texts::template).collect())
    }

    fn create_project(
        &self,
        request: &NewProject,
        task: &TaskContext,
    ) -> Result<ProjectInfo, CoreFailure> {
        if task.is_cancelled() {
            return Err(WbError::Cancelled.into());
        }
        let project = self
            .core
            .create_project_as(&ProjectRequest {
                folder: request.folder.clone(),
                name: request.name.clone(),
                template: request.template.clone(),
                language: request.language,
                profile: request.profile,
                asks_for: request.asks_for(),
            })
            .map_err(|error| self.fail_outside(&error, &request.folder))?;
        self.left
            .note(&project.left_over, &self.inside(&project.folder));
        Ok(self.info(&project))
    }

    fn open_project(&self, folder: &Path) -> Result<ProjectInfo, CoreFailure> {
        let opened = self.open(folder)?;
        // The runs are gone already, only their files are left of removals that were ended in
        // between. What still cannot go, or not in a folder open for reading only, keeps nobody
        // from opening the project; the next time tries again.
        let _ = self.core.finish_run_removals(&opened);
        Ok(self.info(&opened))
    }

    fn trust_project(
        &self,
        folder: &Path,
        up_to: SafetyProfile,
    ) -> Result<ProjectInfo, CoreFailure> {
        let project = self
            .core
            .trust_project(folder, up_to)
            .map_err(|error| self.fail_outside(&error, folder))?;
        Ok(self.info(&project))
    }

    fn blocks(
        &self,
        project: &ProjectInfo,
        task: &TaskContext,
    ) -> Result<Vec<BlockInfo>, CoreFailure> {
        let opened = self.open_for(&project.folder, task)?;
        let blocks = self
            .core
            .blocks_cancellable(Some(&opened), &|| task.is_cancelled())
            .map_err(|error| unless_cancelled(task, self.fail(&error, &opened.folder)))?;
        let shown = self.inside(&opened.folder);
        Ok(blocks
            .iter()
            .map(|block| {
                // The state of the block says what is wrong with a file that cannot be read.
                let own = block.file.is_some();
                let source = own
                    .then(|| self.core.block_text(&opened, &block.id).ok().flatten())
                    .flatten()
                    .map(|source| source.text);
                let origin = match &block.origin {
                    Some(origin) => Some(origin.clone()),
                    None if own => self.core.variant_origin(&opened, &block.id).ok().flatten(),
                    None => None,
                };
                block_info(block, source, origin, &shown)
            })
            .collect())
    }

    fn load_graph(&self, project: &ProjectInfo, path: &str) -> Result<Graph, CoreFailure> {
        let opened = self.open(&project.folder)?;
        self.core
            .load_graph(&opened, path)
            .map_err(|error| self.fail(&error, &opened.folder))
    }

    fn load_recipe(&self, project: &ProjectInfo, path: &str) -> Result<Recipe, CoreFailure> {
        let opened = self.open(&project.folder)?;
        self.core
            .load_recipe(&opened, path)
            .map_err(|error| self.fail(&error, &opened.folder))
    }

    fn save_graph(
        &self,
        project: &ProjectInfo,
        path: &str,
        graph: &Graph,
    ) -> Result<(), CoreFailure> {
        let opened = self.open(&project.folder)?;
        let left = self
            .core
            .save_graph(&opened, path, graph, GraphWrite::Replace)
            .map_err(|error| self.fail(&error, &opened.folder))?;
        self.left.note(&left, &self.inside(&opened.folder));
        Ok(())
    }

    fn load_graph_with_layout(
        &self,
        project: &ProjectInfo,
        path: &str,
    ) -> Result<GraphFile, CoreFailure> {
        let opened = self.open(&project.folder)?;
        let read = self
            .core
            .load_graph_with_layout(&opened, path)
            .map_err(|error| self.fail(&error, &opened.folder))?;
        Ok(GraphFile {
            graph: read.graph,
            fingerprint: read.fingerprint,
            layout: match read.layout {
                easylabs_core::LayoutFile::Missing => LayoutFile::Missing,
                easylabs_core::LayoutFile::Read(layout) => LayoutFile::Read(layout),
                easylabs_core::LayoutFile::Unusable(error) => {
                    LayoutFile::Unusable(self.fail(&error, &opened.folder))
                }
            },
        })
    }

    fn save_graph_with_layout(
        &self,
        project: &ProjectInfo,
        path: &str,
        graph: &Graph,
        layout: &GraphLayout,
        base: &GraphBase,
    ) -> Result<GraphSaved, CoreFailure> {
        let opened = self.open(&project.folder)?;
        let saved = self
            .core
            .save_graph_with_layout(&opened, path, graph, layout, &core_base(base))
            .map_err(|error| self.fail(&error, &opened.folder))?;
        let shown = self.inside(&opened.folder);
        self.left.note(&saved.left_over, &shown);
        // The arrangement alone failed: nobody else sees what its write could not remove.
        if let Some(error) = &saved.layout_error {
            self.left.note(error.left_over(), &shown);
        }
        Ok(GraphSaved {
            fingerprint: saved.fingerprint,
            layout_failure: saved
                .layout_error
                .map(|error| self.fail(&error, &opened.folder)),
            set_aside: saved.set_aside,
        })
    }

    /// Checks the graph with the worker, which goes on behind a problem as far as it can. A
    /// broken structure and a block of the project that cannot be used are the one problem of a
    /// check that knows nothing else. The dataset `data` is not used: a check with data needs a
    /// whole recipe.
    fn check_graph(
        &self,
        project: &ProjectInfo,
        graph: &Graph,
        _data: Option<&str>,
        task: &TaskContext,
    ) -> Result<GraphCheck, CoreFailure> {
        let opened = self.open_for(&project.folder, task)?;
        let checked = self
            .core
            .survey_graph_cancellable(&opened, graph, &|| task.is_cancelled());
        if task.is_cancelled() {
            return Err(WbError::Cancelled.into());
        }
        match checked {
            Ok(summary) => Ok(graph_check(summary, &self.inside(&opened.folder))),
            Err(error) if error.is_graph_problem() => Ok(GraphCheck {
                problems: vec![self.fail(&error, &opened.folder)],
                ..GraphCheck::default()
            }),
            Err(error) => Err(self.fail(&error, &opened.folder)),
        }
    }

    /// The datasets of the project a recipe can use. A dataset whose description cannot be
    /// read is left out, because the window needs a description for every dataset it lists; it
    /// is among [`Core::unusable_datasets`]. So is one of pictures, sounds or videos
    /// ([`Core::media_datasets`]).
    fn datasets(
        &self,
        project: &ProjectInfo,
        task: &TaskContext,
    ) -> Result<Vec<DatasetInfo>, CoreFailure> {
        let opened = self.open_for(&project.folder, task)?;
        let states = self
            .core
            .datasets_cancellable(&opened, &|| task.is_cancelled())
            .map_err(|error| {
                unless_cancelled(task, dataset_failure(&error, &self.inside(&opened.folder)))
            })?;
        Ok(states.iter().filter_map(dataset_info).collect())
    }

    fn import_dataset(
        &self,
        project: &ProjectInfo,
        file: &Path,
        hold_out: Option<HoldOut>,
        task: &TaskContext,
    ) -> Result<DatasetAdded, CoreFailure> {
        self.take_file(project, file, hold_out, task)
    }

    fn hold_out_part(
        &self,
        project: &ProjectInfo,
        dataset: &str,
        name: &str,
        hold_out: HoldOut,
        task: &TaskContext,
    ) -> Result<DatasetAdded, CoreFailure> {
        self.make_parts(project, dataset, name, hold_out, task)
    }

    fn preview_dataset(
        &self,
        project: &ProjectInfo,
        dataset: &str,
        split: &str,
        items: usize,
    ) -> Result<DatasetPreview, CoreFailure> {
        let opened = self.open(&project.folder)?;
        let sample = self
            .core
            .preview_dataset(&opened, dataset, split, items)
            .map_err(|error| dataset_failure(&error, &self.inside(&opened.folder)))?;
        Ok(DatasetPreview {
            dataset: dataset.to_owned(),
            split: split.to_owned(),
            items: sample.items,
            total: sample.total,
        })
    }

    fn devices(&self, task: &TaskContext) -> Result<Vec<DeviceInfo>, CoreFailure> {
        if task.is_cancelled() {
            return Err(WbError::Cancelled.into());
        }
        let devices = self
            .core
            .devices_cancellable(&|| task.is_cancelled())
            .map_err(|error| unless_cancelled(task, failure(&error, &self.shown)))?;
        Ok(devices
            .into_iter()
            .map(|device| DeviceInfo {
                kind: device.kind,
                name: device.name,
                repeats_exactly: device.repeats_exactly,
            })
            .collect())
    }

    fn runs(&self, project: &ProjectInfo) -> Result<Vec<RunSummary>, CoreFailure> {
        self.runs_of(&self.open(&project.folder)?, None, &|| false)
    }

    fn run_detail(&self, project: &ProjectInfo, run: &RunId) -> Result<RunDetail, CoreFailure> {
        self.detail_of(&self.open(&project.folder)?, run)
    }

    fn runs_for(
        &self,
        project: &ProjectInfo,
        task: &TaskContext,
    ) -> Result<Vec<RunSummary>, CoreFailure> {
        self.runs_until_cancelled(project, None, task)
    }

    fn runs_among(
        &self,
        project: &ProjectInfo,
        among: &BTreeSet<RunId>,
        task: &TaskContext,
    ) -> Result<Vec<RunSummary>, CoreFailure> {
        self.runs_until_cancelled(project, Some(among), task)
    }

    fn run_marks(&self, project: &ProjectInfo) -> Result<BTreeMap<RunId, String>, CoreFailure> {
        let opened = self.open(&project.folder)?;
        let marks = self
            .core
            .run_marks(&opened)
            .map_err(|error| self.fail(&error, &opened.folder))?;
        let marks = marks.into_iter();
        Ok(marks.map(|(run, mark)| (RunId::new(run), mark)).collect())
    }

    fn run_detail_for(
        &self,
        project: &ProjectInfo,
        run: &RunId,
        task: &TaskContext,
    ) -> Result<RunDetail, CoreFailure> {
        let opened = self.open_for(&project.folder, task)?;
        let detail = self.detail_of(&opened, run);
        if task.is_cancelled() {
            return Err(WbError::Cancelled.into());
        }
        detail
    }

    fn run_events(
        &self,
        project: &ProjectInfo,
        run: &RunId,
        task: &TaskContext,
        visit: &mut dyn FnMut(&Event),
    ) -> Result<RunLog, CoreFailure> {
        let opened = self.open_for(&project.folder, task)?;
        let shown = self.inside(&opened.folder);
        let log = self
            .core
            .run_events(&opened, run.as_str(), &mut |event| {
                if !task.is_cancelled() {
                    visit(&shown_event(event, &shown));
                }
            })
            .map_err(|error| unless_cancelled(task, self.fail(&error, &opened.folder)))?;
        if task.is_cancelled() {
            return Err(WbError::Cancelled.into());
        }
        Ok(run_log(&log))
    }

    fn run_graph(&self, project: &ProjectInfo, run: &RunId) -> Result<Option<Graph>, CoreFailure> {
        let opened = self.open(&project.folder)?;
        self.core
            .run_graph(&opened, run.as_str())
            .map_err(|error| self.fail(&error, &opened.folder))
    }

    fn changed_since_run(
        &self,
        project: &ProjectInfo,
        run: &RunId,
        task: &TaskContext,
    ) -> Result<Option<ChangedInput>, CoreFailure> {
        let opened = self.open_for(&project.folder, task)?;
        self.core
            .changed_since(&opened, run.as_str(), &|| task.is_cancelled())
            .map(|changed| changed.map(changed_input))
            .map_err(|error| unless_cancelled(task, self.fail(&error, &opened.folder)))
    }

    fn start_run(
        &self,
        project: &ProjectInfo,
        recipe: &Recipe,
        confirm_free: bool,
    ) -> Result<JobTicket, CoreFailure> {
        self.start_run_with(
            project,
            recipe,
            RunOptions {
                confirm_free,
                ..RunOptions::default()
            },
        )
    }

    fn resume_run(
        &self,
        project: &ProjectInfo,
        run: &RunId,
        confirm_free: bool,
    ) -> Result<JobTicket, CoreFailure> {
        self.resume_run_with(
            project,
            run,
            RunOptions {
                confirm_free,
                ..RunOptions::default()
            },
        )
    }

    fn start_choices(
        &self,
        project: &ProjectInfo,
        task: &TaskContext,
    ) -> Result<Vec<StartChoice>, CoreFailure> {
        self.choices(project, task)
    }

    fn take_model(
        &self,
        project: &ProjectInfo,
        offer: &ModelOffer,
        task: &TaskContext,
    ) -> Result<ModelInfo, CoreFailure> {
        self.take(project, offer, task)
    }

    fn check_recipe(
        &self,
        project: &ProjectInfo,
        recipe: &Recipe,
        task: &TaskContext,
    ) -> Result<RecipeCheck, CoreFailure> {
        self.checked_recipe(project, recipe, task)
    }

    fn preference_datasets(
        &self,
        project: &ProjectInfo,
        task: &TaskContext,
    ) -> Result<Vec<String>, CoreFailure> {
        self.datasets_of_pairs(project, task)
    }

    fn describe_preferences(
        &self,
        project: &ProjectInfo,
        dataset: &str,
        task: &TaskContext,
    ) -> Result<PreferenceInfo, CoreFailure> {
        self.describe_pairs(project, dataset, task)
    }

    fn cancel_job(&self, job: JobId) -> Result<(), CoreFailure> {
        if !self.board.runs(job) {
            return Err(failure(&CoreError::UnknownJob { job: job.0 }, &self.shown));
        }
        self.core
            .cancel_job(easylabs_core::JobId(job.0))
            .map_err(|error| failure(&error, &self.shown))
    }

    fn export_run(
        &self,
        project: &ProjectInfo,
        run: &RunId,
        folder: &Path,
        choice: &ExportChoice,
        task: &TaskContext,
    ) -> Result<ExportInfo, CoreFailure> {
        self.export(project, run, folder, choice, task)
    }

    fn parse_seeds(&self, text: &str) -> Result<Vec<u64>, CoreFailure> {
        self.seeds(text)
    }

    fn create_seed_group(
        &self,
        project: &ProjectInfo,
        recipe: &Recipe,
        seeds: &[u64],
        task: &TaskContext,
    ) -> Result<SeedGroupInfo, CoreFailure> {
        self.make_group(project, recipe, seeds, task)
    }

    fn next_seed_group_run(
        &self,
        project: &ProjectInfo,
        group: &SeedGroupId,
        confirm_free: bool,
    ) -> Result<Option<SeedGroupRun>, CoreFailure> {
        let options = RunOptions {
            confirm_free,
            ..RunOptions::default()
        };
        self.next_group_run(project, group, options)
    }

    fn seed_groups(
        &self,
        project: &ProjectInfo,
        task: &TaskContext,
    ) -> Result<Vec<SeedGroupId>, CoreFailure> {
        self.group_names(project, task)
    }

    fn seed_group(
        &self,
        project: &ProjectInfo,
        group: &SeedGroupId,
        task: &TaskContext,
    ) -> Result<SeedGroupInfo, CoreFailure> {
        self.group(project, group, task)
    }

    fn take_left_behind(&self) -> Vec<LeftBehind> {
        self.left.take()
    }

    fn active_jobs(&self) -> Vec<ActiveJob> {
        self.board.active()
    }

    fn wait_for_jobs(&self, limit: Duration) -> bool {
        self.board.wait_until_idle(limit)
    }

    fn create_variant(
        &self,
        project: &ProjectInfo,
        block: &BlockId,
    ) -> Result<VariantInfo, CoreFailure> {
        let opened = self.open(&project.folder)?;
        let made = self
            .core
            .create_variant(&opened, block)
            .map_err(|error| self.fail(&error, &opened.folder))?;
        self.left
            .note(&made.left_over, &self.inside(&opened.folder));
        Ok(VariantInfo {
            block: made.block,
            origin: made.origin,
            file: PathBuf::from(made.file),
        })
    }

    fn create_block(
        &self,
        project: &ProjectInfo,
        block: &NewBlock,
    ) -> Result<BlockMade, CoreFailure> {
        let opened = self.open(&project.folder)?;
        let request = BlockRequest {
            name: block.name.clone(),
            kind: block.kind,
            language: block.language,
        };
        let made = self
            .core
            .create_block(&opened, &request)
            .map_err(|error| self.fail(&error, &opened.folder))?;
        self.left
            .note(&made.left_over, &self.inside(&opened.folder));
        Ok(BlockMade {
            block: made.block,
            file: PathBuf::from(made.file),
        })
    }

    fn discard_variant(&self, project: &ProjectInfo, block: &BlockId) -> Result<(), CoreFailure> {
        let opened = self.open(&project.folder)?;
        self.core
            .discard_variant(&opened, block)
            .map_err(|error| self.fail(&error, &opened.folder))
    }

    fn blocks_mark(&self, project: &ProjectInfo) -> Result<String, CoreFailure> {
        let opened = self.open(&project.folder)?;
        self.core
            .blocks_mark(&opened)
            .map_err(|error| self.fail(&error, &opened.folder))
    }

    fn accept_edited_blocks(
        &self,
        project: &ProjectInfo,
        task: &TaskContext,
    ) -> Result<Vec<BlockId>, CoreFailure> {
        let opened = self.open_for(&project.folder, task)?;
        self.core
            .accept_edited_blocks(&opened)
            .map_err(|error| self.fail(&error, &opened.folder))
    }

    fn variant_changes(
        &self,
        project: &ProjectInfo,
        block: &BlockId,
    ) -> Result<VariantDifference, CoreFailure> {
        let opened = self.open(&project.folder)?;
        self.core
            .variant_changes(&opened, block)
            .map(difference)
            .map_err(|error| self.fail(&error, &opened.folder))
    }

    fn evaluate_run(
        &self,
        project: &ProjectInfo,
        run: &RunId,
        choice: &EvaluationChoice,
        task: &TaskContext,
    ) -> Result<EvaluationInfo, CoreFailure> {
        self.evaluate_for(project, run, choice, task)
    }

    fn try_out(
        &self,
        project: &ProjectInfo,
        request: &TryOutRequest,
    ) -> Result<JobTicket, CoreFailure> {
        let opened = self.open(&project.folder)?;
        let handle = self
            .core
            .try_out(&opened, request.run.as_str(), &try_out::options(request))
            .map_err(|error| self.fail(&error, &opened.folder))?;
        Ok(follow(
            handle,
            JobKind::TryOut,
            &self.board,
            &self.left,
            self.inside(&opened.folder),
        ))
    }

    fn commands(&self) -> Vec<CommandSpec> {
        self.core.commands()
    }

    fn unusable_datasets(
        &self,
        project: &ProjectInfo,
        task: &TaskContext,
    ) -> Result<UnusableDatasets, CoreFailure> {
        self.list_unusable(project, task)
    }

    fn dataset_use(
        &self,
        project: &ProjectInfo,
        dataset: &str,
        task: &TaskContext,
    ) -> Result<DatasetUse, CoreFailure> {
        self.users_of(project, dataset, task)
    }

    fn remove_dataset(
        &self,
        project: &ProjectInfo,
        dataset: &str,
        task: &TaskContext,
    ) -> Result<u64, CoreFailure> {
        self.drop_dataset(project, dataset, task)
    }

    fn run_use(
        &self,
        project: &ProjectInfo,
        runs: &[RunId],
        task: &TaskContext,
    ) -> Result<RunUse, CoreFailure> {
        self.use_of_runs(project, runs, task)
    }

    fn remove_run(
        &self,
        project: &ProjectInfo,
        run: &RunId,
        task: &TaskContext,
    ) -> Result<RunRemoval, CoreFailure> {
        self.drop_run(project, run, task)
    }

    fn spare_checkpoints(
        &self,
        project: &ProjectInfo,
        run: &RunId,
        needed: Option<u64>,
        task: &TaskContext,
    ) -> Result<SpareCheckpoints, CoreFailure> {
        self.spare_of_run(project, run, needed, task)
    }

    fn remove_spare_checkpoints(
        &self,
        project: &ProjectInfo,
        run: &RunId,
        files: &[String],
        task: &TaskContext,
    ) -> Result<RunRemoval, CoreFailure> {
        self.drop_spare_of_run(project, run, files, task)
    }

    fn media_datasets(
        &self,
        project: &ProjectInfo,
        task: &TaskContext,
    ) -> Result<MediaDatasets, CoreFailure> {
        self.list_media(project, task)
    }

    fn inspect_media(
        &self,
        project: &ProjectInfo,
        folder: &Path,
        depth: Option<usize>,
        task: &TaskContext,
    ) -> Result<MediaFolder, CoreFailure> {
        self.media_folder(project, folder, depth, task)
    }

    fn import_media(
        &self,
        project: &ProjectInfo,
        folder: &Path,
        choice: &MediaChoice,
        task: &TaskContext,
    ) -> Result<MediaImportInfo, CoreFailure> {
        self.take_media(project, folder, choice, task)
    }

    fn describe_media(
        &self,
        project: &ProjectInfo,
        dataset: &str,
        task: &TaskContext,
    ) -> Result<MediaDescription, CoreFailure> {
        self.media_description(project, dataset, task)
    }

    fn check_media(
        &self,
        project: &ProjectInfo,
        dataset: &str,
        task: &TaskContext,
    ) -> Result<MediaCheckInfo, CoreFailure> {
        self.media_check(project, dataset, task)
    }

    fn remove_media(
        &self,
        project: &ProjectInfo,
        dataset: &str,
        task: &TaskContext,
    ) -> Result<u64, CoreFailure> {
        self.drop_media(project, dataset, task)
    }

    fn remove_media_leftovers(
        &self,
        project: &ProjectInfo,
        dataset: &str,
        task: &TaskContext,
    ) -> Result<u64, CoreFailure> {
        self.drop_media_leftovers(project, dataset, task)
    }

    fn try_out_model(
        &self,
        project: &ProjectInfo,
        run: &RunId,
        task: &TaskContext,
    ) -> Result<TryOutModel, CoreFailure> {
        let opened = self.open_for(&project.folder, task)?;
        let model = self
            .core
            .try_out_model(&opened, run.as_str())
            .map_err(|error| unless_cancelled(task, self.fail(&error, &opened.folder)))?;
        if task.is_cancelled() {
            return Err(WbError::Cancelled.into());
        }
        Ok(try_out::model(model))
    }

    fn machines(&self, _task: &TaskContext) -> Result<Vec<MachineInfo>, CoreFailure> {
        self.listed_machines()
    }

    fn add_machine(&self, connection: &MachineConnection) -> Result<(), CoreFailure> {
        self.enter_machine(connection)
    }

    fn change_machine(&self, connection: &MachineConnection) -> Result<(), CoreFailure> {
        self.replace_machine(connection)
    }

    fn remove_machine(&self, name: &str) -> Result<(), CoreFailure> {
        self.drop_machine(name)
    }

    fn check_machine(&self, name: &str, task: &TaskContext) -> Result<MachineInfo, CoreFailure> {
        self.checked_machine(name, task)
    }

    fn files_to_send(
        &self,
        project: &ProjectInfo,
        recipe: &Recipe,
        task: &TaskContext,
    ) -> Result<Vec<SentFile>, CoreFailure> {
        self.files_for_machine(project, recipe, task)
    }

    fn start_run_on(
        &self,
        project: &ProjectInfo,
        recipe: &Recipe,
        confirm_free: bool,
        agreed: &AgreedStart,
    ) -> Result<JobTicket, CoreFailure> {
        self.run_on(project, recipe, confirm_free, agreed)
    }

    fn reconnect_run(
        &self,
        project: &ProjectInfo,
        run: &RunId,
        same_machine: bool,
    ) -> Result<JobTicket, CoreFailure> {
        self.run_again_from(project, run, same_machine)
    }

    fn give_up_run(&self, project: &ProjectInfo, run: &RunId) -> Result<String, CoreFailure> {
        self.given_up(project, run)
    }

    fn leave_job(&self, job: JobId) -> Result<bool, CoreFailure> {
        self.core
            .leave_job(easylabs_core::JobId(job.0))
            .map_err(|error| failure(&error, &self.shown))
    }

    fn agents(&self, project: &ProjectInfo, task: &TaskContext) -> Result<AgentsInfo, CoreFailure> {
        self.agents_of(project, task)
    }

    fn waiting_agent_proposals(&self, project: &ProjectInfo) -> Result<Option<usize>, CoreFailure> {
        self.waiting_proposals(project)
    }

    fn broken_off_agent_changes(&self, project: &ProjectInfo) -> Result<usize, CoreFailure> {
        self.broken_off_changes(project)
    }

    fn open_to_agents(
        &self,
        project: &ProjectInfo,
        shown: Option<&BTreeSet<AgentRelease>>,
        released: &BTreeSet<AgentRelease>,
        task: &TaskContext,
    ) -> Result<(), CoreFailure> {
        self.let_agents_in(project, shown, released, task)
    }

    fn close_to_agents(
        &self,
        project: &ProjectInfo,
        task: &TaskContext,
    ) -> Result<(), CoreFailure> {
        self.keep_agents_out(project, task)
    }

    fn accept_agent_proposal(
        &self,
        project: &ProjectInfo,
        id: &str,
        sha256: &str,
        task: &TaskContext,
    ) -> Result<String, CoreFailure> {
        self.accept_proposal(project, id, sha256, task)
    }

    fn reject_agent_proposal(
        &self,
        project: &ProjectInfo,
        id: &str,
        sha256: Option<&str>,
        task: &TaskContext,
    ) -> Result<(), CoreFailure> {
        self.reject_proposal(project, id, sha256, task)
    }

    fn undo_agent_change(
        &self,
        project: &ProjectInfo,
        id: &str,
        sha256: &str,
        task: &TaskContext,
    ) -> Result<(), CoreFailure> {
        self.undo_change(project, id, sha256, task)
    }

    fn save_recipe(
        &self,
        project: &ProjectInfo,
        path: &str,
        recipe: &Recipe,
        base: &GraphBase,
    ) -> Result<String, CoreFailure> {
        let opened = self.open(&project.folder)?;
        let saved = self
            .core
            .save_recipe(&opened, path, recipe, &core_base(base))
            .map_err(|error| self.fail(&error, &opened.folder))?;
        self.left
            .note(&saved.left_over, &self.inside(&opened.folder));
        Ok(saved.fingerprint)
    }

    fn look_at_old_project(
        &self,
        folder: &Path,
        task: &TaskContext,
    ) -> Result<OldProject, CoreFailure> {
        self.see_old_project(folder, task)
    }

    fn check_new_folder(&self, old: &OldProject, new: &Path) -> Result<NewFolder, CoreFailure> {
        self.see_new_folder(old, new)
    }

    fn take_over_project(
        &self,
        old: &OldProject,
        new: &Path,
        name: &str,
        task: &TaskContext,
    ) -> Result<OldProjectTaken, CoreFailure> {
        self.take_over(old, new, name, task)
    }

    fn why_no_project(&self, folder: &Path) -> Result<NoProject, CoreFailure> {
        Ok(self.kind_of_folder(folder))
    }
}

/// `base` as the core names it.
fn core_base(base: &GraphBase) -> easylabs_core::GraphBase {
    match base {
        GraphBase::New => easylabs_core::GraphBase::New,
        GraphBase::Read(fingerprint) => easylabs_core::GraphBase::Read(fingerprint.clone()),
        GraphBase::Any => easylabs_core::GraphBase::Any,
    }
}
