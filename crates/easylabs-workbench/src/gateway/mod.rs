//! The gateway from the interface to the core: the trait [`Core`] and the data it carries.
//!
//! The interface never computes and never reads a project file itself; everything goes
//! through this trait. `LiveCore` (crate `easylabs-live`) implements it with `easylabs-core`,
//! [`FakeCore`] (feature `fake`) in memory for the tests of the interface.
//!
//! Every method may take long and must only be called from a background task
//! ([`TaskRunner`](crate::TaskRunner)), never while a frame is drawn.
//!
//! [`FakeCore`]: crate::FakeCore

mod failure;
mod job;
mod types;

// One file per part of the core that is reached through this gateway.
mod agents;
mod dataset_use;
mod evaluate;
mod export;
mod hold_out;
mod lora;
mod machines;
mod media;
mod old_project;
mod own_blocks;
mod preference;
mod run_removal;
mod seed_groups;
mod start;
mod try_out;
mod unusable;

pub use failure::{CoreFailure, FailureDetail};
pub use job::{
    FEED_BATCH, JOB_FEED_EVENT_RESERVE, JobEnd, JobFeed, JobMessage, JobSender, JobSource,
    JobTicket,
};
pub use types::{
    Acceptance, ActiveJob, BlockInfo, BlockTexts, ChangedInput, DatasetInfo, DatasetPreview,
    Difficulty, GraphBase, GraphCheck, GraphFile, GraphSaved, JobId, JobKind, LayoutFile,
    LeftBehind, LocalizedText, NewProject, ProjectInfo, RunDetail, RunId, RunLog, RunState,
    RunSummary, SplitIntegrity, TemplateInfo, VariantInfo,
};

pub use agents::{
    AgentCall, AgentChange, AgentFileState, AgentProposal, AgentRelease, AgentSender, AgentsInfo,
    BrokenOffChange,
};
pub use dataset_use::DatasetUse;
pub use evaluate::{EvaluationChoice, EvaluationInfo, PairsInfo};
pub use export::{ExportChoice, ExportInfo, ExportNaming, ExportedAdapter, ExportedFile};
pub use hold_out::{
    DatasetAdded, FEW_HELD_OUT_PAIRS, HeldOut, HeldParts, HoldOut, PartReport, SplitUnit,
};
pub use lora::{AdapterMatrix, RecipeCheck};
pub use machines::{
    AgreedStart, LeftThere, MachineCard, MachineConnection, MachineFacts, MachineInfo, MachineNews,
    MachineReport, MachineUse, RunPlace, SentFile, SentKind,
};
pub use media::{
    DetailsCount, ExtensionMismatch, MediaBounds, MediaCheckInfo, MediaChoice, MediaDatasetInfo,
    MediaDatasets, MediaDescription, MediaFolder, MediaFormat, MediaImportInfo, MediaKind,
    MediaLabels, MediaSkip, MediaStage, SkippedFile,
};
pub use old_project::{
    CopyPlan, FileOutcome, FileProblem, Handling, ImportReport, Migration, NewFolder, NoProject,
    OldProject, OldProjectStage, OldProjectTaken, REPORT_FILE, ReportItem, SkippedEntry, Survey,
    SurveyEntry,
};
pub use own_blocks::{
    BlockMade, ComparedWith, NewBlock, SourceChange, SourceLine, SourcePlace, VariantDifference,
};
pub use preference::{LengthSummary, PreferenceDescription, PreferenceInfo, chosen_longer_share};
pub use run_removal::{RunRemoval, RunUse, SpareCheckpoints};
pub use seed_groups::{SeedGroupId, SeedGroupInfo, SeedGroupRun, SeedMember};
pub use start::{LearnedIds, ModelInfo, ModelOffer, StartChoice, StartOrigin};
#[cfg(feature = "fake")]
pub(crate) use try_out::number_entries;
pub use try_out::{
    TryOutChance, TryOutCheckpoint, TryOutExample, TryOutInput, TryOutModel, TryOutOutput,
    TryOutReason, TryOutRequest, TryOutSettings,
};
pub use unusable::{DamagedDataset, UnusableDatasets, dataset_name};

use crate::{TaskContext, WbError};
use easylabs_api::{CommandSpec, DeviceInfo};
use easylabs_graph_model::GraphLayout;
use easylabs_ir::{BlockId, Event, Graph, Recipe, SafetyProfile};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
    time::Duration,
};

/// Everything the interface asks of the core.
///
/// Paths of files inside a project (`graphs/main.json`) are relative to the project folder
/// and written with `/`. Each method answers with the data or a [`CoreFailure`]; none of
/// them panics. Methods that take a [`TaskContext`] report progress through it and stop
/// early when it is cancelled, leaving nothing half made.
pub trait Core: Send + Sync + 'static {
    /// The templates a project can start from.
    fn templates(&self) -> Result<Vec<TemplateInfo>, CoreFailure>;

    /// Makes a project folder from a template.
    fn create_project(
        &self,
        request: &NewProject,
        task: &TaskContext,
    ) -> Result<ProjectInfo, CoreFailure>;

    /// Opens the project in `folder`.
    fn open_project(&self, folder: &Path) -> Result<ProjectInfo, CoreFailure>;

    /// Allows runs in the project in `folder` on this machine up to the profile `up_to`,
    /// after the user agreed in the window, and opens it again. A folder from elsewhere is
    /// open for reading only until then.
    fn trust_project(
        &self,
        folder: &Path,
        up_to: SafetyProfile,
    ) -> Result<ProjectInfo, CoreFailure>;

    /// Every block the project can use, its own variants included. Asks a worker; a cancel
    /// of `task` ends the order, and the call answers `WbError::Cancelled`.
    fn blocks(
        &self,
        project: &ProjectInfo,
        task: &TaskContext,
    ) -> Result<Vec<BlockInfo>, CoreFailure>;

    /// Reads the graph file `path`.
    fn load_graph(&self, project: &ProjectInfo, path: &str) -> Result<Graph, CoreFailure>;

    /// Reads the recipe file `path`.
    fn load_recipe(&self, project: &ProjectInfo, path: &str) -> Result<Recipe, CoreFailure>;

    /// Writes `graph` to the graph file `path`, replacing it.
    fn save_graph(
        &self,
        project: &ProjectInfo,
        path: &str,
        graph: &Graph,
    ) -> Result<(), CoreFailure>;

    /// Reads the graph file `path` and the arrangement beside it. Only the graph can fail:
    /// what is wrong with the arrangement is said in [`GraphFile::layout`]. A core without
    /// a way of its own answers `WbError::NotAvailable`.
    fn load_graph_with_layout(
        &self,
        project: &ProjectInfo,
        path: &str,
    ) -> Result<GraphFile, CoreFailure> {
        let _ = (project, path);
        not_available(CoreMethod::LoadGraphWithLayout)
    }

    /// Writes `graph` to the graph file `path`, and then `layout` beside it. `base` says
    /// what the graph was made from: a file that someone else changed or made meanwhile is
    /// not replaced, and the failure says so ([`CoreFailure::is_graph_changed`]). If the
    /// graph is saved and the arrangement cannot be, the call succeeds and
    /// [`GraphSaved::layout_failure`] says why. A core without a way of its own answers
    /// `WbError::NotAvailable`.
    fn save_graph_with_layout(
        &self,
        project: &ProjectInfo,
        path: &str,
        graph: &Graph,
        layout: &GraphLayout,
        base: &GraphBase,
    ) -> Result<GraphSaved, CoreFailure> {
        let _ = (project, path, graph, layout, base);
        not_available(CoreMethod::SaveGraphWithLayout)
    }

    /// Checks `graph` without running it: the type of every output and every problem. `data`
    /// names the dataset whose fields feed the graph, if one is chosen. Asks a worker; a
    /// cancel of `task` ends the order, and the call answers `WbError::Cancelled`.
    fn check_graph(
        &self,
        project: &ProjectInfo,
        graph: &Graph,
        data: Option<&str>,
        task: &TaskContext,
    ) -> Result<GraphCheck, CoreFailure>;

    /// The datasets of the project, each split read once to compare it with its manifest; a
    /// cancel of `task` stops the reading, and the call answers `WbError::Cancelled`.
    fn datasets(
        &self,
        project: &ProjectInfo,
        task: &TaskContext,
    ) -> Result<Vec<DatasetInfo>, CoreFailure>;

    /// Takes `file` into the project as a new dataset, with a part of it held back for
    /// checking if `hold_out` says so. A file that cannot be divided is taken in whole, and
    /// the answer says why ([`DatasetAdded::held_out`]).
    fn import_dataset(
        &self,
        project: &ProjectInfo,
        file: &Path,
        hold_out: Option<HoldOut>,
        task: &TaskContext,
    ) -> Result<DatasetAdded, CoreFailure>;

    /// Makes the new dataset `name` of `dataset`, which has only the part to train on, with a
    /// part of it held back for checking. `dataset` stays as it is; one that cannot be
    /// divided is refused.
    fn hold_out_part(
        &self,
        project: &ProjectInfo,
        dataset: &str,
        name: &str,
        hold_out: HoldOut,
        task: &TaskContext,
    ) -> Result<DatasetAdded, CoreFailure> {
        let _ = (project, dataset, name, hold_out, task);
        not_available(CoreMethod::HoldOutPart)
    }

    /// The first `items` entries of a split.
    fn preview_dataset(
        &self,
        project: &ProjectInfo,
        dataset: &str,
        split: &str,
        items: usize,
    ) -> Result<DatasetPreview, CoreFailure>;

    /// The devices a run can compute on. Asks a worker; a cancel of `task` ends the order,
    /// and the call answers `WbError::Cancelled`.
    fn devices(&self, task: &TaskContext) -> Result<Vec<DeviceInfo>, CoreFailure>;

    /// The runs of the project.
    fn runs(&self, project: &ProjectInfo) -> Result<Vec<RunSummary>, CoreFailure>;

    /// Everything about one run.
    fn run_detail(&self, project: &ProjectInfo, run: &RunId) -> Result<RunDetail, CoreFailure>;

    /// The runs of the project as [`Core::runs`] reads them, for a task that can be
    /// cancelled: a cancel of `task` ends the call, also while it waits for the project,
    /// and the call answers `WbError::Cancelled`. Without a way of its own, a core looks at
    /// `task` before and after reading.
    fn runs_for(
        &self,
        project: &ProjectInfo,
        task: &TaskContext,
    ) -> Result<Vec<RunSummary>, CoreFailure> {
        unless_cancelled(task, || self.runs(project))
    }

    /// Those runs of the project that are in `among`, as [`Core::runs_for`] reads them; one that
    /// is gone is left out. Without a way of its own, a core reads every run for it.
    fn runs_among(
        &self,
        project: &ProjectInfo,
        among: &BTreeSet<RunId>,
        task: &TaskContext,
    ) -> Result<Vec<RunSummary>, CoreFailure> {
        let mut runs = self.runs_for(project, task)?;
        runs.retain(|summary| among.contains(&summary.run));
        Ok(runs)
    }

    /// A mark of every run of the project: another one once the run went on, ended, was given up
    /// on its machine or lost checkpoints to free their space, whichever program did it. Cheap, so
    /// that the window can ask again and again and read only the runs whose mark differs
    /// ([`Core::runs_among`]). A run that is only being made may have a mark before [`Core::runs`]
    /// lists it.
    fn run_marks(&self, project: &ProjectInfo) -> Result<BTreeMap<RunId, String>, CoreFailure> {
        let _ = project;
        not_available(CoreMethod::RunMarks)
    }

    /// Everything about one run as [`Core::run_detail`] reads it, for a task that can be
    /// cancelled, as [`Core::runs_for`].
    fn run_detail_for(
        &self,
        project: &ProjectInfo,
        run: &RunId,
        task: &TaskContext,
    ) -> Result<RunDetail, CoreFailure> {
        unless_cancelled(task, || self.run_detail(project, run))
    }

    /// Reads the event log of `run` and passes every event to `visit`, in order, as it
    /// streams by, and returns what the log says ([`RunLog`]). Nothing holds the whole log:
    /// a caller that keeps events bounds what it keeps. This takes as long as reading the
    /// file; a cancel of `task` ends the visits, and the call answers `WbError::Cancelled`.
    fn run_events(
        &self,
        project: &ProjectInfo,
        run: &RunId,
        task: &TaskContext,
        visit: &mut dyn FnMut(&Event),
    ) -> Result<RunLog, CoreFailure>;

    /// The graph `run` was computed from, as the core keeps it with the run; `None` if the
    /// run has no such copy. A core without a way of its own answers
    /// `WbError::NotAvailable`.
    fn run_graph(&self, project: &ProjectInfo, run: &RunId) -> Result<Option<Graph>, CoreFailure> {
        let _ = (project, run);
        not_available(CoreMethod::RunGraph)
    }

    /// What the project no longer has as it was for `run`, so that another run of its recipe
    /// would not repeat it with another seed; `None` if a new run would be made from the same.
    /// This reads the files of the data and the weights whole; a cancel of `task` ends it, and the
    /// call answers `WbError::Cancelled`. A core without a way of its own answers
    /// `WbError::NotAvailable`.
    fn changed_since_run(
        &self,
        project: &ProjectInfo,
        run: &RunId,
        task: &TaskContext,
    ) -> Result<Option<ChangedInput>, CoreFailure> {
        let _ = (project, run, task);
        not_available(CoreMethod::ChangedSinceRun)
    }

    /// Starts a run with `recipe`. `confirm_free` is the answer the user gave in the window
    /// to whether this run may use the free profile; the core binds it to the project, the
    /// run it starts and the recipe ([`FreeConfirmation`](easylabs_ir::FreeConfirmation)).
    /// The limits of the run come from the profile in effect for the project
    /// ([`EffectiveProfile::run_limits`](easylabs_ir::EffectiveProfile::run_limits)).
    fn start_run(
        &self,
        project: &ProjectInfo,
        recipe: &Recipe,
        confirm_free: bool,
    ) -> Result<JobTicket, CoreFailure>;

    /// Continues a run from its last checkpoint, under the profile in effect for the project
    /// now; its manifest grants nothing. `confirm_free` is the answer the user gave in the
    /// window, just now, to whether this resume may use the free profile, as for
    /// [`Core::start_run`]: it counts for this continuation only, and a confirmation given
    /// for an earlier start of the run grants nothing.
    fn resume_run(
        &self,
        project: &ProjectInfo,
        run: &RunId,
        confirm_free: bool,
    ) -> Result<JobTicket, CoreFailure>;

    /// Asks a job to stop. A run keeps its last checkpoint. The job ends when its feed says
    /// so ([`JobMessage::Ended`]), which may take a moment; until then it is among the
    /// [`active_jobs`](Self::active_jobs).
    fn cancel_job(&self, job: JobId) -> Result<(), CoreFailure>;

    /// The jobs that run now, oldest first. Never waits, so a frame may ask.
    fn active_jobs(&self) -> Vec<ActiveJob> {
        Vec::new()
    }

    /// Waits until no job runs, at most `limit`; `true` if none runs. For closing the
    /// program after its runs were asked to stop; only from a background task.
    fn wait_for_jobs(&self, limit: Duration) -> bool {
        let _ = limit;
        self.active_jobs().is_empty()
    }

    /// The temporary files calls and jobs of the core could not remove since the last call,
    /// each once, for the window to tell the user. Never waits, so a frame may ask.
    fn take_left_behind(&self) -> Vec<LeftBehind> {
        Vec::new()
    }

    /// Copies the source of `block` into the project as a new block that can be changed.
    fn create_variant(
        &self,
        project: &ProjectInfo,
        block: &BlockId,
    ) -> Result<VariantInfo, CoreFailure>;

    /// Removes a variant made with [`create_variant`](Self::create_variant).
    fn discard_variant(&self, project: &ProjectInfo, block: &BlockId) -> Result<(), CoreFailure>;

    /// Lets a trained model answer an input; the answer arrives through the job feed
    /// ([`JobMessage::Output`]). Everything that can be said about the input is checked
    /// before this returns; nothing is trained and the run stays as it is.
    /// [`cancel_job`](Self::cancel_job) stops the answer at any time.
    fn try_out(
        &self,
        project: &ProjectInfo,
        request: &TryOutRequest,
    ) -> Result<JobTicket, CoreFailure>;

    /// The commands of the command line, to show the command behind an action.
    fn commands(&self) -> Vec<CommandSpec>;

    // What follows answers "not available" until a core offers it. Every method that can
    // take long gets the task it runs in, last.

    /// Everything the weights of a new run can come from: the runs of the project and the
    /// models taken into it, also those that cannot be chosen now ([`StartChoice::blocked`]).
    fn start_choices(
        &self,
        project: &ProjectInfo,
        task: &TaskContext,
    ) -> Result<Vec<StartChoice>, CoreFailure> {
        let _ = (project, task);
        not_available(CoreMethod::StartChoices)
    }

    /// Takes a model the library installed into the project, so that runs can start from
    /// it. Downloads nothing.
    fn take_model(
        &self,
        project: &ProjectInfo,
        offer: &ModelOffer,
        task: &TaskContext,
    ) -> Result<ModelInfo, CoreFailure> {
        let _ = (project, offer, task);
        not_available(CoreMethod::TakeModel)
    }

    /// Checks `recipe` with the model it trains, without training: how many numbers train,
    /// how many stay, and which matrices its adapter is added to.
    fn check_recipe(
        &self,
        project: &ProjectInfo,
        recipe: &Recipe,
        task: &TaskContext,
    ) -> Result<RecipeCheck, CoreFailure> {
        let _ = (project, recipe, task);
        not_available(CoreMethod::CheckRecipe)
    }

    /// The names of the datasets of [`Core::datasets`] that hold preference pairs, sorted.
    fn preference_datasets(
        &self,
        project: &ProjectInfo,
        task: &TaskContext,
    ) -> Result<Vec<String>, CoreFailure> {
        let _ = (project, task);
        not_available(CoreMethod::PreferenceDatasets)
    }

    /// Describes the dataset of preference pairs called `dataset`, read once.
    fn describe_preferences(
        &self,
        project: &ProjectInfo,
        dataset: &str,
        task: &TaskContext,
    ) -> Result<PreferenceInfo, CoreFailure> {
        let _ = (project, dataset, task);
        not_available(CoreMethod::DescribePreferences)
    }

    /// Writes the model of a checkpoint of `run` to `folder`, which may not exist yet or has
    /// to be empty, outside the project. Reports progress and can be cancelled only while the
    /// adapter of a run is computed into its model; once it writes, it goes on to its end. A
    /// failure leaves nothing behind.
    fn export_run(
        &self,
        project: &ProjectInfo,
        run: &RunId,
        folder: &Path,
        choice: &ExportChoice,
        task: &TaskContext,
    ) -> Result<ExportInfo, CoreFailure> {
        let _ = (project, run, folder, choice, task);
        not_available(CoreMethod::ExportRun)
    }

    /// Reads seeds as a person writes them, `1,2,3` or `1-5`. Never waits, so a frame may
    /// ask.
    fn parse_seeds(&self, text: &str) -> Result<Vec<u64>, CoreFailure> {
        let _ = text;
        not_available(CoreMethod::ParseSeeds)
    }

    /// Makes a group of runs of `recipe` that differ only in their seed, one per entry of
    /// `seeds`, in that order; the seed in `recipe` does not count. No run starts yet.
    fn create_seed_group(
        &self,
        project: &ProjectInfo,
        recipe: &Recipe,
        seeds: &[u64],
        task: &TaskContext,
    ) -> Result<SeedGroupInfo, CoreFailure> {
        let _ = (project, recipe, seeds, task);
        not_available(CoreMethod::CreateSeedGroup)
    }

    /// Starts or continues the next run of `group` that is not finished, in the order of its
    /// seeds; none once every run is finished. Call it again when the job it gave has ended.
    /// `confirm_free` is the answer the user gave in the window, as for [`Core::start_run`]: a
    /// call without it is refused in the free profile. One answer may count for the calls of
    /// one group in a row, never for another group or once the group has stopped.
    fn next_seed_group_run(
        &self,
        project: &ProjectInfo,
        group: &SeedGroupId,
        confirm_free: bool,
    ) -> Result<Option<SeedGroupRun>, CoreFailure> {
        let _ = (project, group, confirm_free);
        not_available(CoreMethod::NextSeedGroupRun)
    }

    /// The names of the groups of the project, sorted.
    fn seed_groups(
        &self,
        project: &ProjectInfo,
        task: &TaskContext,
    ) -> Result<Vec<SeedGroupId>, CoreFailure> {
        let _ = (project, task);
        not_available(CoreMethod::SeedGroups)
    }

    /// Everything about one group.
    fn seed_group(
        &self,
        project: &ProjectInfo,
        group: &SeedGroupId,
        task: &TaskContext,
    ) -> Result<SeedGroupInfo, CoreFailure> {
        let _ = (project, group, task);
        not_available(CoreMethod::SeedGroup)
    }

    /// Measures a checkpoint of `run` on data, without training and without changing the
    /// run.
    fn evaluate_run(
        &self,
        project: &ProjectInfo,
        run: &RunId,
        choice: &EvaluationChoice,
        task: &TaskContext,
    ) -> Result<EvaluationInfo, CoreFailure> {
        let _ = (project, run, choice, task);
        not_available(CoreMethod::EvaluateRun)
    }

    /// The datasets of text that are there and cannot be used: damaged ones, and imports and
    /// divisions that were stopped. They are not among [`Core::datasets`], because no recipe can
    /// use one, but each holds its name.
    fn unusable_datasets(
        &self,
        project: &ProjectInfo,
        task: &TaskContext,
    ) -> Result<UnusableDatasets, CoreFailure> {
        let _ = (project, task);
        not_available(CoreMethod::UnusableDatasets)
    }

    /// What uses the dataset of text called `dataset`: what a person has to know before they
    /// remove it. Nothing is changed.
    fn dataset_use(
        &self,
        project: &ProjectInfo,
        dataset: &str,
        task: &TaskContext,
    ) -> Result<DatasetUse, CoreFailure> {
        let _ = (project, dataset, task);
        not_available(CoreMethod::DatasetUse)
    }

    /// Removes the dataset of text called `dataset` with its files, and returns how many files
    /// that were. The file it was added from stays, and so do every run and every recipe. While
    /// a run computes with it, and if one of its files was changed, nothing is removed.
    ///
    /// One whose description is damaged ([`UnusableDatasets::damaged`]) goes as well. Nobody can
    /// check then whether its files were changed, so the question before it has to say that.
    fn remove_dataset(
        &self,
        project: &ProjectInfo,
        dataset: &str,
        task: &TaskContext,
    ) -> Result<u64, CoreFailure> {
        let _ = (project, dataset, task);
        not_available(CoreMethod::RemoveDataset)
    }

    /// What in the project has to do with `runs`: what a person has to know before they remove
    /// them. One that is removed together with another needs nothing of it any more. Nothing is
    /// changed. If one of them cannot be removed, the answer is why, as [`Core::remove_run`]
    /// would say it.
    fn run_use(
        &self,
        project: &ProjectInfo,
        runs: &[RunId],
        task: &TaskContext,
    ) -> Result<RunUse, CoreFailure> {
        let _ = (project, runs, task);
        not_available(CoreMethod::RunUse)
    }

    /// Removes `run` with its model, its events and everything else in its folder. The data, the
    /// graphs, the recipes and every other run stay. While the run computes, here or on another
    /// machine, and if something in its folder is not of a run, nothing is removed. Once it
    /// began, a removal is not stopped.
    fn remove_run(
        &self,
        project: &ProjectInfo,
        run: &RunId,
        task: &TaskContext,
    ) -> Result<RunRemoval, CoreFailure> {
        let _ = (project, run, task);
        not_available(CoreMethod::RemoveRun)
    }

    /// The checkpoints of the finished run `run` that nothing needs any more: all but the last
    /// one and those that another run, a group with several seeds or a recipe begins with.
    /// `needed` is the step of one more, if there is one: the recipe on screen may begin with it
    /// without being saved yet. A run that is not finished has none to spare. Nothing is changed.
    fn spare_checkpoints(
        &self,
        project: &ProjectInfo,
        run: &RunId,
        needed: Option<u64>,
        task: &TaskContext,
    ) -> Result<SpareCheckpoints, CoreFailure> {
        let _ = (project, run, needed, task);
        not_available(CoreMethod::SpareCheckpoints)
    }

    /// Removes those of the `files` that are checkpoints of `run` which nothing needs.
    /// [`Core::spare_checkpoints`] tells of them, and no other one goes. The run stays finished,
    /// with its last checkpoint and its whole curve, and [`Core::run_events`] leaves out the
    /// checkpoints that are gone. While something else uses the run, nothing is removed. Once it
    /// began, a removal is not stopped.
    fn remove_spare_checkpoints(
        &self,
        project: &ProjectInfo,
        run: &RunId,
        files: &[String],
        task: &TaskContext,
    ) -> Result<RunRemoval, CoreFailure> {
        let _ = (project, run, files, task);
        not_available(CoreMethod::RemoveSpareCheckpoints)
    }

    /// The media datasets of the project. They are not among [`Core::datasets`], because no
    /// recipe can use one.
    fn media_datasets(
        &self,
        project: &ProjectInfo,
        task: &TaskContext,
    ) -> Result<MediaDatasets, CoreFailure> {
        let _ = (project, task);
        not_available(CoreMethod::MediaDatasets)
    }

    /// Counts what an import of `folder` would look at, `depth` subfolders deep (as deep as
    /// an import looks if none), and says how much the profile of the project allows. No
    /// file is opened and nothing is written.
    fn inspect_media(
        &self,
        project: &ProjectInfo,
        folder: &Path,
        depth: Option<usize>,
        task: &TaskContext,
    ) -> Result<MediaFolder, CoreFailure> {
        let _ = (project, folder, depth, task);
        not_available(CoreMethod::InspectMedia)
    }

    /// Takes the pictures, sounds and videos in `folder` into the project as a new media
    /// dataset. A cancel leaves no dataset; what is left of the import is named among
    /// [`MediaDatasets::unfinished`].
    fn import_media(
        &self,
        project: &ProjectInfo,
        folder: &Path,
        choice: &MediaChoice,
        task: &TaskContext,
    ) -> Result<MediaImportInfo, CoreFailure> {
        let _ = (project, folder, choice, task);
        not_available(CoreMethod::ImportMedia)
    }

    /// Describes the media dataset called `dataset`, after checking every file of it.
    fn describe_media(
        &self,
        project: &ProjectInfo,
        dataset: &str,
        task: &TaskContext,
    ) -> Result<MediaDescription, CoreFailure> {
        let _ = (project, dataset, task);
        not_available(CoreMethod::DescribeMedia)
    }

    /// Checks every file of the media dataset called `dataset` against its manifest.
    fn check_media(
        &self,
        project: &ProjectInfo,
        dataset: &str,
        task: &TaskContext,
    ) -> Result<MediaCheckInfo, CoreFailure> {
        let _ = (project, dataset, task);
        not_available(CoreMethod::CheckMedia)
    }

    /// Removes the media dataset called `dataset` with its copies, and returns how many
    /// files that were. The files it was made from stay.
    fn remove_media(
        &self,
        project: &ProjectInfo,
        dataset: &str,
        task: &TaskContext,
    ) -> Result<u64, CoreFailure> {
        let _ = (project, dataset, task);
        not_available(CoreMethod::RemoveMedia)
    }

    /// Removes what is left of the stopped import called `dataset`, whatever it took in (one
    /// of [`MediaDatasets::unfinished`] or [`UnusableDatasets::unfinished`]), and returns how
    /// many files that were.
    fn remove_media_leftovers(
        &self,
        project: &ProjectInfo,
        dataset: &str,
        task: &TaskContext,
    ) -> Result<u64, CoreFailure> {
        let _ = (project, dataset, task);
        not_available(CoreMethod::RemoveMediaLeftovers)
    }

    /// What the model of `run` takes as an input for [`Core::try_out`] and what it answers
    /// with, with its checkpoints and inputs to choose from.
    fn try_out_model(
        &self,
        project: &ProjectInfo,
        run: &RunId,
        task: &TaskContext,
    ) -> Result<TryOutModel, CoreFailure> {
        let _ = (project, run, task);
        not_available(CoreMethod::TryOutModel)
    }

    /// Makes a new block in the project, as `block` says: a short example of its kind that
    /// passes its acceptance check and can be used at once, in a source the user can change.
    /// Replaces nothing: a name that is taken gets a number in the id.
    fn create_block(
        &self,
        project: &ProjectInfo,
        block: &NewBlock,
    ) -> Result<BlockMade, CoreFailure> {
        let _ = (project, block);
        not_available(CoreMethod::CreateBlock)
    }

    /// A mark of the files that describe the blocks of the project: it differs once one of
    /// them was made, changed or removed. Cheap, so that the window can ask again and again
    /// and read the blocks only when it differs.
    fn blocks_mark(&self, project: &ProjectInfo) -> Result<String, CoreFailure> {
        let _ = project;
        not_available(CoreMethod::BlocksMark)
    }

    /// Takes over the sources of blocks that were changed in an editor, so that
    /// [`Core::blocks`] checks them as they are now, and names those blocks. Only in a
    /// project the user allowed.
    fn accept_edited_blocks(
        &self,
        project: &ProjectInfo,
        task: &TaskContext,
    ) -> Result<Vec<BlockId>, CoreFailure> {
        let _ = (project, task);
        not_available(CoreMethod::AcceptEditedBlocks)
    }

    /// How the variant `block` differs from the block it was made from.
    fn variant_changes(
        &self,
        project: &ProjectInfo,
        block: &BlockId,
    ) -> Result<VariantDifference, CoreFailure> {
        let _ = (project, block);
        not_available(CoreMethod::VariantChanges)
    }

    /// What the user needs to decide about the agents of the project: what these may see,
    /// their proposals with what each would change, and what they asked for. Only for a
    /// project the user allowed.
    fn agents(&self, project: &ProjectInfo, task: &TaskContext) -> Result<AgentsInfo, CoreFailure> {
        let _ = (project, task);
        not_available(CoreMethod::Agents)
    }

    /// How many proposals of agents wait in the project, with those whose change was broken
    /// off; none while the project is not open to agents. Cheap, so that the window can ask
    /// again and again.
    fn waiting_agent_proposals(&self, project: &ProjectInfo) -> Result<Option<usize>, CoreFailure> {
        let _ = project;
        not_available(CoreMethod::WaitingAgentProposals)
    }

    /// How many changes agents proposed were broken off half way in the project, so that a
    /// file may hold part of one; also while the project is not open to agents. None in a
    /// project the user did not allow. It may wait for a change that is being made, so the
    /// window asks when a project opens and after something was decided.
    fn broken_off_agent_changes(&self, project: &ProjectInfo) -> Result<usize, CoreFailure> {
        let _ = project;
        not_available(CoreMethod::BrokenOffAgentChanges)
    }

    /// Lets agents read descriptions and figures of the project and what `released` names,
    /// and propose changes; what `released` does not name is taken back. Only after the user
    /// said so in the window, which showed that agents may see `shown`, or none while the
    /// project was not open to them. Refused, with nothing changed, if something else holds by
    /// now.
    fn open_to_agents(
        &self,
        project: &ProjectInfo,
        shown: Option<&BTreeSet<AgentRelease>>,
        released: &BTreeSet<AgentRelease>,
        task: &TaskContext,
    ) -> Result<(), CoreFailure> {
        let _ = (project, shown, released, task);
        not_available(CoreMethod::OpenToAgents)
    }

    /// Lets agents see nothing of the project any more, from their next request on. Their
    /// proposals stay until the user decides on them.
    fn close_to_agents(
        &self,
        project: &ProjectInfo,
        task: &TaskContext,
    ) -> Result<(), CoreFailure> {
        let _ = (project, task);
        not_available(CoreMethod::CloseToAgents)
    }

    /// Accepts the proposal `id`, which the user was shown as `sha256`
    /// ([`AgentChange::sha256`]): writes its file, and returns which one that is. Refused, with
    /// nothing changed, are a proposal that is not the one that was shown and one whose file
    /// was changed since the agent read it.
    fn accept_agent_proposal(
        &self,
        project: &ProjectInfo,
        id: &str,
        sha256: &str,
        task: &TaskContext,
    ) -> Result<String, CoreFailure> {
        let _ = (project, id, sha256, task);
        not_available(CoreMethod::AcceptAgentProposal)
    }

    /// Rejects the proposal `id`: removes it and changes nothing else. `sha256` is the
    /// [`AgentChange::sha256`] the user was shown, or none for one that cannot be carried out.
    fn reject_agent_proposal(
        &self,
        project: &ProjectInfo,
        id: &str,
        sha256: Option<&str>,
        task: &TaskContext,
    ) -> Result<(), CoreFailure> {
        let _ = (project, id, sha256, task);
        not_available(CoreMethod::RejectAgentProposal)
    }

    /// Undoes the change of the proposal `id` that was broken off; the proposal waits for a
    /// decision again. `sha256` is what [`BrokenOffChange::sha256`] gave.
    fn undo_agent_change(
        &self,
        project: &ProjectInfo,
        id: &str,
        sha256: &str,
        task: &TaskContext,
    ) -> Result<(), CoreFailure> {
        let _ = (project, id, sha256, task);
        not_available(CoreMethod::UndoAgentChange)
    }

    /// Looks at the folder `folder` of the earlier application: every file, its format and
    /// what EasyLabs makes of it. Nothing is written. A folder without any file that only the
    /// earlier application wrote is refused, and so is a project of EasyLabs.
    fn look_at_old_project(
        &self,
        folder: &Path,
        task: &TaskContext,
    ) -> Result<OldProject, CoreFailure> {
        let _ = (folder, task);
        not_available(CoreMethod::LookAtOldProject)
    }

    /// Whether `old` can be taken over into the folder `new`, and whether an earlier attempt
    /// stopped there. Refused is a folder with anything else in it, one that lies in the old
    /// folder or around it, and one on a drive without room. Nothing is written.
    fn check_new_folder(&self, old: &OldProject, new: &Path) -> Result<NewFolder, CoreFailure> {
        let _ = (old, new);
        not_available(CoreMethod::CheckNewFolder)
    }

    /// Takes `old` over into the folder `new` as the project `name`, which is then open for
    /// reading only. The old folder is only read.
    ///
    /// Unlike every other method, one that is cancelled or fails part way leaves what it wrote:
    /// the folder is no project, [`Core::check_new_folder`] says [`NewFolder::Unfinished`], and
    /// the same call goes on there. Nothing is removed without such a call.
    fn take_over_project(
        &self,
        old: &OldProject,
        new: &Path,
        name: &str,
        task: &TaskContext,
    ) -> Result<OldProjectTaken, CoreFailure> {
        let _ = (old, new, name, task);
        not_available(CoreMethod::TakeOverProject)
    }

    /// What `folder`, which does not open as a project, may be instead. A quick look.
    fn why_no_project(&self, folder: &Path) -> Result<NoProject, CoreFailure> {
        let _ = folder;
        not_available(CoreMethod::WhyNoProject)
    }

    /// The machines of the settings, in the order they were entered. Connects to none.
    fn machines(&self, task: &TaskContext) -> Result<Vec<MachineInfo>, CoreFailure> {
        let _ = task;
        not_available(CoreMethod::Machines)
    }

    /// Enters a machine in the settings. Connects to nothing.
    fn add_machine(&self, connection: &MachineConnection) -> Result<(), CoreFailure> {
        let _ = connection;
        not_available(CoreMethod::AddMachine)
    }

    /// Changes how the machine that has the name of `connection` is reached. It then has to be
    /// checked again. Connects to nothing.
    fn change_machine(&self, connection: &MachineConnection) -> Result<(), CoreFailure> {
        let _ = connection;
        not_available(CoreMethod::ChangeMachine)
    }

    /// Removes the machine `name` from the settings. Nothing on the machine changes, and a run
    /// that computes there goes on.
    fn remove_machine(&self, name: &str) -> Result<(), CoreFailure> {
        let _ = name;
        not_available(CoreMethod::RemoveMachine)
    }

    /// Connects to the machine `name` and finds out whether runs can be computed there and
    /// what it has, which the settings then hold. Only after the user asked for it.
    fn check_machine(&self, name: &str, task: &TaskContext) -> Result<MachineInfo, CoreFailure> {
        let _ = (name, task);
        not_available(CoreMethod::CheckMachine)
    }

    /// Everything that would go to another machine for a new run of `recipe`, the program that
    /// computes there first. Nothing is written or sent. Fails if the program is missing.
    fn files_to_send(
        &self,
        project: &ProjectInfo,
        recipe: &Recipe,
        task: &TaskContext,
    ) -> Result<Vec<SentFile>, CoreFailure> {
        let _ = (project, recipe, task);
        not_available(CoreMethod::FilesToSend)
    }

    /// Starts a run with `recipe` that the machine of `agreed` computes, as
    /// [`Core::start_run`] does on this computer. Connects to the machine, sends the files of
    /// [`Core::files_to_send`] and says through the feed what it does
    /// ([`JobMessage::Machine`]). Fails with `EL-CORE-188` before anything is sent if the files
    /// or the connection are not those of `agreed` any more.
    fn start_run_on(
        &self,
        project: &ProjectInfo,
        recipe: &Recipe,
        confirm_free: bool,
        agreed: &AgreedStart,
    ) -> Result<JobTicket, CoreFailure> {
        let _ = (project, recipe, confirm_free, agreed);
        not_available(CoreMethod::StartRunOn)
    }

    /// Connects again to `run`, which is or was on another machine ([`RunSummary::place`]):
    /// the job goes on with its events where the log ends, or removes what is left of the run
    /// there if it is over. Only after the user asked for it. Fails with `EL-CORE-185` before
    /// anything is asked of the machine if that has another connection now than when the run was
    /// sent there. `same_machine` says that the user confirmed that it is the same machine all
    /// the same: the job then looks for the folder of the run first, and without it nothing
    /// changes, here or there.
    fn reconnect_run(
        &self,
        project: &ProjectInfo,
        run: &RunId,
        same_machine: bool,
    ) -> Result<JobTicket, CoreFailure> {
        let _ = (project, run, same_machine);
        not_available(CoreMethod::ReconnectRun)
    }

    /// Gives `run` up on its machine, which is not coming back: the run can go on here from the
    /// last checkpoint that was fetched, and what was not fetched is lost for the project.
    /// Connects to nothing; the run may still compute there, and its files stay there. Returns
    /// the name of its folder in the working folder of the machine; if nobody can read which
    /// machine that is, what the names of its folders begin with, and a `*`. Only after the user
    /// confirmed it.
    fn give_up_run(&self, project: &ProjectInfo, run: &RunId) -> Result<String, CoreFailure> {
        let _ = (project, run);
        not_available(CoreMethod::GiveUpRun)
    }

    /// Lets go of a job whose run another machine computes: the job ends, the run goes on
    /// there. Returns whether it was let go of; a job on this computer is not touched.
    fn leave_job(&self, job: JobId) -> Result<bool, CoreFailure> {
        let _ = job;
        not_available(CoreMethod::LeaveJob)
    }

    /// Writes `recipe` to the recipe file `path`, and makes the file if it is missing.
    /// `base` says what the recipe was made from, as for
    /// [`save_graph_with_layout`](Self::save_graph_with_layout): a file that someone else
    /// changed or made meanwhile is not replaced, and the failure says so
    /// ([`CoreFailure::is_recipe_changed`]). Also a recipe that no run can start from yet is
    /// saved. Returns the fingerprint of the file now, for the next save. A core without a
    /// way of its own answers `WbError::NotAvailable`.
    fn save_recipe(
        &self,
        project: &ProjectInfo,
        path: &str,
        recipe: &Recipe,
        base: &GraphBase,
    ) -> Result<String, CoreFailure> {
        let _ = (project, path, recipe, base);
        not_available(CoreMethod::SaveRecipe)
    }
}

/// The answer of a core that does not offer `method`.
fn not_available<T>(method: CoreMethod) -> Result<T, CoreFailure> {
    let method = method.name();
    Err(WbError::NotAvailable { method }.into())
}

/// The methods of [`Core`], by name: for counting calls and forcing failures in tests, and
/// for naming a method that is not available yet.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum CoreMethod {
    /// [`Core::templates`]
    Templates,
    /// [`Core::create_project`]
    CreateProject,
    /// [`Core::open_project`]
    OpenProject,
    /// [`Core::trust_project`]
    TrustProject,
    /// [`Core::blocks`]
    Blocks,
    /// [`Core::load_graph`]
    LoadGraph,
    /// [`Core::load_recipe`]
    LoadRecipe,
    /// [`Core::save_graph`]
    SaveGraph,
    /// [`Core::check_graph`]
    CheckGraph,
    /// [`Core::datasets`]
    Datasets,
    /// [`Core::import_dataset`]
    ImportDataset,
    /// [`Core::preview_dataset`]
    PreviewDataset,
    /// [`Core::devices`]
    Devices,
    /// [`Core::runs`]
    Runs,
    /// [`Core::run_detail`]
    RunDetail,
    /// [`Core::run_events`]
    RunEvents,
    /// [`Core::start_run`]
    StartRun,
    /// [`Core::resume_run`]
    ResumeRun,
    /// [`Core::cancel_job`]
    CancelJob,
    /// [`Core::create_variant`]
    CreateVariant,
    /// [`Core::discard_variant`]
    DiscardVariant,
    /// [`Core::try_out`]
    TryOut,
    /// [`Core::start_choices`]
    StartChoices,
    /// [`Core::take_model`]
    TakeModel,
    /// [`Core::check_recipe`]
    CheckRecipe,
    /// [`Core::preference_datasets`]
    PreferenceDatasets,
    /// [`Core::describe_preferences`]
    DescribePreferences,
    /// [`Core::export_run`]
    ExportRun,
    /// [`Core::parse_seeds`]
    ParseSeeds,
    /// [`Core::create_seed_group`]
    CreateSeedGroup,
    /// [`Core::next_seed_group_run`]
    NextSeedGroupRun,
    /// [`Core::seed_groups`]
    SeedGroups,
    /// [`Core::seed_group`]
    SeedGroup,
    /// [`Core::evaluate_run`]
    EvaluateRun,
    /// [`Core::media_datasets`]
    MediaDatasets,
    /// [`Core::inspect_media`]
    InspectMedia,
    /// [`Core::import_media`]
    ImportMedia,
    /// [`Core::describe_media`]
    DescribeMedia,
    /// [`Core::check_media`]
    CheckMedia,
    /// [`Core::remove_media`]
    RemoveMedia,
    /// [`Core::remove_media_leftovers`]
    RemoveMediaLeftovers,
    /// [`Core::try_out_model`]
    TryOutModel,
    /// [`Core::load_graph_with_layout`]
    LoadGraphWithLayout,
    /// [`Core::save_graph_with_layout`]
    SaveGraphWithLayout,
    /// [`Core::run_graph`]
    RunGraph,
    /// [`Core::create_block`]
    CreateBlock,
    /// [`Core::changed_since_run`]
    ChangedSinceRun,
    /// [`Core::blocks_mark`]
    BlocksMark,
    /// [`Core::accept_edited_blocks`]
    AcceptEditedBlocks,
    /// [`Core::variant_changes`]
    VariantChanges,
    /// [`Core::agents`]
    Agents,
    /// [`Core::waiting_agent_proposals`]
    WaitingAgentProposals,
    /// [`Core::broken_off_agent_changes`]
    BrokenOffAgentChanges,
    /// [`Core::open_to_agents`]
    OpenToAgents,
    /// [`Core::close_to_agents`]
    CloseToAgents,
    /// [`Core::accept_agent_proposal`]
    AcceptAgentProposal,
    /// [`Core::reject_agent_proposal`]
    RejectAgentProposal,
    /// [`Core::undo_agent_change`]
    UndoAgentChange,
    /// [`Core::hold_out_part`]
    HoldOutPart,
    /// [`Core::unusable_datasets`]
    UnusableDatasets,
    /// [`Core::dataset_use`]
    DatasetUse,
    /// [`Core::remove_dataset`]
    RemoveDataset,
    /// [`Core::run_use`]
    RunUse,
    /// [`Core::remove_run`]
    RemoveRun,
    /// [`Core::look_at_old_project`]
    LookAtOldProject,
    /// [`Core::check_new_folder`]
    CheckNewFolder,
    /// [`Core::take_over_project`]
    TakeOverProject,
    /// [`Core::why_no_project`]
    WhyNoProject,
    /// [`Core::machines`]
    Machines,
    /// [`Core::add_machine`]
    AddMachine,
    /// [`Core::change_machine`]
    ChangeMachine,
    /// [`Core::remove_machine`]
    RemoveMachine,
    /// [`Core::check_machine`]
    CheckMachine,
    /// [`Core::files_to_send`]
    FilesToSend,
    /// [`Core::start_run_on`]
    StartRunOn,
    /// [`Core::reconnect_run`]
    ReconnectRun,
    /// [`Core::give_up_run`]
    GiveUpRun,
    /// [`Core::leave_job`]
    LeaveJob,
    /// [`Core::save_recipe`]
    SaveRecipe,
    /// [`Core::run_marks`]
    RunMarks,
    /// [`Core::spare_checkpoints`]
    SpareCheckpoints,
    /// [`Core::remove_spare_checkpoints`]
    RemoveSpareCheckpoints,
}

impl CoreMethod {
    /// Every method that can fail.
    pub const ALL: [CoreMethod; 82] = [
        Self::Templates,
        Self::CreateProject,
        Self::OpenProject,
        Self::TrustProject,
        Self::Blocks,
        Self::LoadGraph,
        Self::LoadRecipe,
        Self::SaveGraph,
        Self::CheckGraph,
        Self::Datasets,
        Self::ImportDataset,
        Self::PreviewDataset,
        Self::Devices,
        Self::Runs,
        Self::RunDetail,
        Self::RunEvents,
        Self::StartRun,
        Self::ResumeRun,
        Self::CancelJob,
        Self::CreateVariant,
        Self::DiscardVariant,
        Self::TryOut,
        Self::StartChoices,
        Self::TakeModel,
        Self::CheckRecipe,
        Self::PreferenceDatasets,
        Self::DescribePreferences,
        Self::ExportRun,
        Self::ParseSeeds,
        Self::CreateSeedGroup,
        Self::NextSeedGroupRun,
        Self::SeedGroups,
        Self::SeedGroup,
        Self::EvaluateRun,
        Self::MediaDatasets,
        Self::InspectMedia,
        Self::ImportMedia,
        Self::DescribeMedia,
        Self::CheckMedia,
        Self::RemoveMedia,
        Self::RemoveMediaLeftovers,
        Self::TryOutModel,
        Self::LoadGraphWithLayout,
        Self::SaveGraphWithLayout,
        Self::RunGraph,
        Self::CreateBlock,
        Self::ChangedSinceRun,
        Self::BlocksMark,
        Self::AcceptEditedBlocks,
        Self::VariantChanges,
        Self::Agents,
        Self::WaitingAgentProposals,
        Self::BrokenOffAgentChanges,
        Self::OpenToAgents,
        Self::CloseToAgents,
        Self::AcceptAgentProposal,
        Self::RejectAgentProposal,
        Self::UndoAgentChange,
        Self::HoldOutPart,
        Self::UnusableDatasets,
        Self::DatasetUse,
        Self::RemoveDataset,
        Self::RunUse,
        Self::RemoveRun,
        Self::LookAtOldProject,
        Self::CheckNewFolder,
        Self::TakeOverProject,
        Self::WhyNoProject,
        Self::Machines,
        Self::AddMachine,
        Self::ChangeMachine,
        Self::RemoveMachine,
        Self::CheckMachine,
        Self::FilesToSend,
        Self::StartRunOn,
        Self::ReconnectRun,
        Self::GiveUpRun,
        Self::LeaveJob,
        Self::SaveRecipe,
        Self::RunMarks,
        Self::SpareCheckpoints,
        Self::RemoveSpareCheckpoints,
    ];

    /// The name of the method, as in the trait.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Templates => "templates",
            Self::CreateProject => "create_project",
            Self::OpenProject => "open_project",
            Self::TrustProject => "trust_project",
            Self::Blocks => "blocks",
            Self::LoadGraph => "load_graph",
            Self::LoadRecipe => "load_recipe",
            Self::SaveGraph => "save_graph",
            Self::CheckGraph => "check_graph",
            Self::Datasets => "datasets",
            Self::ImportDataset => "import_dataset",
            Self::PreviewDataset => "preview_dataset",
            Self::Devices => "devices",
            Self::Runs => "runs",
            Self::RunDetail => "run_detail",
            Self::RunEvents => "run_events",
            Self::StartRun => "start_run",
            Self::ResumeRun => "resume_run",
            Self::CancelJob => "cancel_job",
            Self::CreateVariant => "create_variant",
            Self::DiscardVariant => "discard_variant",
            Self::TryOut => "try_out",
            Self::StartChoices => "start_choices",
            Self::TakeModel => "take_model",
            Self::CheckRecipe => "check_recipe",
            Self::PreferenceDatasets => "preference_datasets",
            Self::DescribePreferences => "describe_preferences",
            Self::ExportRun => "export_run",
            Self::ParseSeeds => "parse_seeds",
            Self::CreateSeedGroup => "create_seed_group",
            Self::NextSeedGroupRun => "next_seed_group_run",
            Self::SeedGroups => "seed_groups",
            Self::SeedGroup => "seed_group",
            Self::EvaluateRun => "evaluate_run",
            Self::MediaDatasets => "media_datasets",
            Self::InspectMedia => "inspect_media",
            Self::ImportMedia => "import_media",
            Self::DescribeMedia => "describe_media",
            Self::CheckMedia => "check_media",
            Self::RemoveMedia => "remove_media",
            Self::RemoveMediaLeftovers => "remove_media_leftovers",
            Self::TryOutModel => "try_out_model",
            Self::LoadGraphWithLayout => "load_graph_with_layout",
            Self::SaveGraphWithLayout => "save_graph_with_layout",
            Self::RunGraph => "run_graph",
            Self::CreateBlock => "create_block",
            Self::ChangedSinceRun => "changed_since_run",
            Self::BlocksMark => "blocks_mark",
            Self::AcceptEditedBlocks => "accept_edited_blocks",
            Self::VariantChanges => "variant_changes",
            Self::Agents => "agents",
            Self::WaitingAgentProposals => "waiting_agent_proposals",
            Self::BrokenOffAgentChanges => "broken_off_agent_changes",
            Self::OpenToAgents => "open_to_agents",
            Self::CloseToAgents => "close_to_agents",
            Self::AcceptAgentProposal => "accept_agent_proposal",
            Self::RejectAgentProposal => "reject_agent_proposal",
            Self::UndoAgentChange => "undo_agent_change",
            Self::HoldOutPart => "hold_out_part",
            Self::UnusableDatasets => "unusable_datasets",
            Self::DatasetUse => "dataset_use",
            Self::RemoveDataset => "remove_dataset",
            Self::RunUse => "run_use",
            Self::RemoveRun => "remove_run",
            Self::LookAtOldProject => "look_at_old_project",
            Self::CheckNewFolder => "check_new_folder",
            Self::TakeOverProject => "take_over_project",
            Self::WhyNoProject => "why_no_project",
            Self::Machines => "machines",
            Self::AddMachine => "add_machine",
            Self::ChangeMachine => "change_machine",
            Self::RemoveMachine => "remove_machine",
            Self::CheckMachine => "check_machine",
            Self::FilesToSend => "files_to_send",
            Self::StartRunOn => "start_run_on",
            Self::ReconnectRun => "reconnect_run",
            Self::GiveUpRun => "give_up_run",
            Self::LeaveJob => "leave_job",
            Self::SaveRecipe => "save_recipe",
            Self::RunMarks => "run_marks",
            Self::SpareCheckpoints => "spare_checkpoints",
            Self::RemoveSpareCheckpoints => "remove_spare_checkpoints",
        }
    }
}

/// What `read` answers, or `WbError::Cancelled` if `task` was cancelled before or while it
/// read: what a cancelled call read is not used.
fn unless_cancelled<T>(
    task: &TaskContext,
    read: impl FnOnce() -> Result<T, CoreFailure>,
) -> Result<T, CoreFailure> {
    let cancelled = || CoreFailure::from(WbError::Cancelled);
    if task.is_cancelled() {
        return Err(cancelled());
    }
    let answer = read();
    if task.is_cancelled() {
        return Err(cancelled());
    }
    answer
}
