//! The answers of [`FakeCore`] to every method of [`Core`].

use super::state::{FakeProject, FakeRun, not_found};
use super::{CheckRule, FakeCore, agents::FakeAgents};
use crate::{
    Acceptance, AgentRelease, AgentsInfo, AgreedStart, DatasetAdded, DatasetUse, EvaluationChoice,
    EvaluationInfo, ExportChoice, ExportInfo, HoldOut, MachineConnection, MachineInfo,
    MediaCheckInfo, MediaChoice, MediaDatasets, MediaDescription, MediaFolder, MediaImportInfo,
    ModelInfo, ModelOffer, NewFolder, NoProject, OldProject, OldProjectTaken, PreferenceInfo,
    RecipeCheck, RunRemoval, RunUse, SeedGroupId, SeedGroupInfo, SeedGroupRun, SentFile,
    SpareCheckpoints, StartChoice, TryOutModel, TryOutRequest, UnusableDatasets,
};
use crate::{
    ActiveJob, BlockInfo, BlockMade, ChangedInput, Core, CoreFailure, CoreMethod, DatasetInfo,
    DatasetPreview, GraphBase, GraphCheck, GraphFile, GraphSaved, JobId, JobTicket, LayoutFile,
    NewBlock, NewProject, ProjectInfo, RunDetail, RunId, RunLog, RunSummary, TaskContext,
    TemplateInfo, VariantDifference, VariantInfo, WbError,
};
use easylabs_api::{CommandSpec, DeviceInfo};
use easylabs_graph_model::GraphLayout;
use easylabs_ir::{
    BlockId, DeviceChoice, EffectiveProfile, Event, Graph, Hardware, JsonFile, Limits, ProjectFile,
    ProjectTrust, Recipe, RequestedProfile, SafetyProfile,
};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
};

/// The limits of a project: those of the profile in effect for it on `hardware`, or, for a
/// folder open for reading only, those of the learning profile, as the real core gives
/// them: nothing freer than for a folder allowed in the strictest profile.
pub(super) fn project_limits(profile: &EffectiveProfile, hardware: &Hardware) -> Limits {
    profile
        .profile()
        .unwrap_or(SafetyProfile::Learning)
        .limits(hardware)
}

/// Refuses to remove the variant `block` while one of `graphs` or of `recipes` uses it, as the
/// real core does.
fn refuse_while_used(
    block: &BlockId,
    graphs: &BTreeMap<String, Graph>,
    recipes: &BTreeMap<String, Recipe>,
) -> Result<(), CoreFailure> {
    let in_graph = graphs
        .iter()
        .find(|(_, graph)| graph.nodes.iter().any(|node| node.block == *block))
        .map(|(file, _)| ("graph", file));
    let in_recipe = || {
        recipes
            .iter()
            .find(|(_, recipe)| {
                [&recipe.loss, &recipe.optimizer, &recipe.schedule]
                    .iter()
                    .any(|used| used.id == *block)
            })
            .map(|(file, _)| ("recipe", file))
    };
    match in_graph.or_else(in_recipe) {
        Some((what, file)) => Err(CoreFailure::other(
            "EL-CORE-022",
            format!("the variant \"{block}\": the {what} {file} uses it; remove it there first"),
        )),
        None => Ok(()),
    }
}

impl Core for FakeCore {
    fn templates(&self) -> Result<Vec<TemplateInfo>, CoreFailure> {
        self.enter(CoreMethod::Templates, None)?;
        Ok(self.setup.templates.clone())
    }

    fn create_project(
        &self,
        request: &NewProject,
        task: &TaskContext,
    ) -> Result<ProjectInfo, CoreFailure> {
        self.enter(CoreMethod::CreateProject, Some(task))?;
        if !self
            .setup
            .templates
            .iter()
            .any(|template| template.id == request.template)
        {
            return Err(not_found("template", &request.template));
        }
        if self.lock().projects.contains_key(&request.folder) {
            return Err(WbError::AlreadyExists {
                what: "project",
                name: request.folder.display().to_string(),
            }
            .into());
        }
        let total = 1 + self.setup.graphs.len() + self.setup.recipes.len();
        for done in 0..total {
            if task.is_cancelled() {
                return Err(WbError::Cancelled.into());
            }
            task.report(done as u64, Some(total as u64), None);
        }
        // The user makes the project in the window and chooses its profile there: that is
        // the user's approval of the new folder up to that profile.
        let requested = RequestedProfile::new(request.asks_for());
        let profile = EffectiveProfile::decide(
            requested,
            ProjectTrust::Approved {
                up_to: request.profile,
            },
        );
        let mut file = ProjectFile::new(request.name.clone());
        file.safety_profile = requested;
        file.language = request.language;
        let info = ProjectInfo {
            folder: request.folder.clone(),
            file,
            profile,
            limits: project_limits(&profile, &self.setup.hardware),
            graphs: self.setup.graphs.keys().cloned().collect(),
            recipes: self.setup.recipes.keys().cloned().collect(),
        };
        let project = FakeProject {
            info: info.clone(),
            profile,
            graphs: self.setup.graphs.clone(),
            recipes: self.setup.recipes.clone(),
            layouts: BTreeMap::new(),
            variants: Vec::new(),
            edited: Vec::new(),
            blocks_mark: 0,
            datasets: self.setup.datasets.clone(),
            runs: BTreeMap::new(),
            agents: FakeAgents::default(),
        };
        let mut state = self.lock();
        if task.is_cancelled() {
            return Err(WbError::Cancelled.into());
        }
        state.projects.insert(request.folder.clone(), project);
        task.report(total as u64, Some(total as u64), None);
        Ok(info)
    }

    fn open_project(&self, folder: &Path) -> Result<ProjectInfo, CoreFailure> {
        self.enter(CoreMethod::OpenProject, None)?;
        Ok(self.lock().project(folder)?.info.clone())
    }

    fn trust_project(
        &self,
        folder: &Path,
        up_to: SafetyProfile,
    ) -> Result<ProjectInfo, CoreFailure> {
        self.enter(CoreMethod::TrustProject, None)?;
        let mut state = self.lock();
        let known = state.project_mut(folder)?;
        let profile = EffectiveProfile::decide(
            known.info.file.safety_profile,
            ProjectTrust::Approved { up_to },
        );
        known.profile = profile;
        known.info.profile = profile;
        known.info.limits = project_limits(&profile, &self.setup.hardware);
        Ok(known.info.clone())
    }

    fn blocks(
        &self,
        project: &ProjectInfo,
        task: &TaskContext,
    ) -> Result<Vec<BlockInfo>, CoreFailure> {
        self.enter(CoreMethod::Blocks, Some(task))?;
        let state = self.lock();
        let known = state.project(&project.folder)?;
        // Nothing of a project runs before the user allows it: its blocks stay unchecked.
        let allowed = known.profile.profile().is_some();
        let own = known.variants.iter().cloned().map(|info| BlockInfo {
            acceptance: if allowed {
                info.acceptance
            } else {
                Acceptance::NotChecked
            },
            ..info
        });
        Ok(self.setup.blocks.iter().cloned().chain(own).collect())
    }

    fn load_graph(&self, project: &ProjectInfo, path: &str) -> Result<Graph, CoreFailure> {
        self.enter(CoreMethod::LoadGraph, None)?;
        let state = self.lock();
        state
            .project(&project.folder)?
            .graphs
            .get(path)
            .cloned()
            .ok_or_else(|| not_found("graph", path))
    }

    fn load_recipe(&self, project: &ProjectInfo, path: &str) -> Result<Recipe, CoreFailure> {
        self.enter(CoreMethod::LoadRecipe, None)?;
        let state = self.lock();
        state
            .project(&project.folder)?
            .recipes
            .get(path)
            .cloned()
            .ok_or_else(|| not_found("recipe", path))
    }

    fn save_graph(
        &self,
        project: &ProjectInfo,
        path: &str,
        graph: &Graph,
    ) -> Result<(), CoreFailure> {
        self.enter(CoreMethod::SaveGraph, None)?;
        self.refuse_when_read_only(project)?;
        let mut state = self.lock();
        let known = state.project_mut(&project.folder)?;
        known.put_graph(path, graph.clone());
        Ok(())
    }

    fn load_graph_with_layout(
        &self,
        project: &ProjectInfo,
        path: &str,
    ) -> Result<GraphFile, CoreFailure> {
        self.enter(CoreMethod::LoadGraphWithLayout, None)?;
        let state = self.lock();
        let known = state.project(&project.folder)?;
        let graph = known
            .graphs
            .get(path)
            .cloned()
            .ok_or_else(|| not_found("graph", path))?;
        let layout = match known.layouts.get(path) {
            None => LayoutFile::Missing,
            Some(Ok(layout)) => LayoutFile::Read(layout.clone()),
            Some(Err(failure)) => LayoutFile::Unusable(failure.clone()),
        };
        Ok(GraphFile {
            fingerprint: graph.fingerprint()?,
            graph,
            layout,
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
        self.enter(CoreMethod::SaveGraphWithLayout, None)?;
        self.refuse_when_read_only(project)?;
        let fingerprint = graph.fingerprint()?;
        let mut state = self.lock();
        let layout_failure = state.layout_save_failure.clone();
        let known = state.project_mut(&project.folder)?;
        if let Some(found) = known.graphs.get(path) {
            let found = found.fingerprint()?;
            let mine = match base {
                GraphBase::New => false,
                GraphBase::Read(read) => *read == found,
                GraphBase::Any => true,
            };
            if !mine && found != fingerprint {
                return Err(CoreFailure::graph_changed(path));
            }
        }
        known.put_graph(path, graph.clone());
        let mut set_aside = None;
        if layout_failure.is_none() {
            let before = known.layouts.insert(path.to_owned(), Ok(layout.clone()));
            if matches!(before, Some(Err(_))) {
                let name = path.strip_suffix(".json").unwrap_or(path);
                set_aside = Some(format!("{name}.layout.json.old-1"));
            }
        }
        Ok(GraphSaved {
            fingerprint,
            layout_failure,
            set_aside,
        })
    }

    fn check_graph(
        &self,
        project: &ProjectInfo,
        graph: &Graph,
        _data: Option<&str>,
        task: &TaskContext,
    ) -> Result<GraphCheck, CoreFailure> {
        self.enter(CoreMethod::CheckGraph, Some(task))?;
        self.lock().project(&project.folder)?;
        Ok(match &self.setup.check {
            CheckRule::Fixed(check) => check.clone(),
            CheckRule::Computed(rule) => rule(graph),
        })
    }

    fn datasets(
        &self,
        project: &ProjectInfo,
        task: &TaskContext,
    ) -> Result<Vec<DatasetInfo>, CoreFailure> {
        self.enter(CoreMethod::Datasets, Some(task))?;
        Ok(self.lock().project(&project.folder)?.datasets.clone())
    }

    fn import_dataset(
        &self,
        project: &ProjectInfo,
        file: &Path,
        hold_out: Option<HoldOut>,
        task: &TaskContext,
    ) -> Result<DatasetAdded, CoreFailure> {
        self.answer_import_dataset(project, file, hold_out, task)
    }

    fn hold_out_part(
        &self,
        project: &ProjectInfo,
        dataset: &str,
        name: &str,
        hold_out: HoldOut,
        task: &TaskContext,
    ) -> Result<DatasetAdded, CoreFailure> {
        self.answer_hold_out_part(project, dataset, name, hold_out, task)
    }

    fn preview_dataset(
        &self,
        project: &ProjectInfo,
        dataset: &str,
        split: &str,
        items: usize,
    ) -> Result<DatasetPreview, CoreFailure> {
        self.enter(CoreMethod::PreviewDataset, None)?;
        self.lock().project(&project.folder)?;
        let all = self
            .setup
            .previews
            .get(&(dataset.to_owned(), split.to_owned()))
            .ok_or_else(|| not_found("split", &format!("{dataset}/{split}")))?;
        Ok(DatasetPreview {
            dataset: dataset.to_owned(),
            split: split.to_owned(),
            items: all.iter().take(items).cloned().collect(),
            total: Some(all.len() as u64),
        })
    }

    fn devices(&self, task: &TaskContext) -> Result<Vec<DeviceInfo>, CoreFailure> {
        self.enter(CoreMethod::Devices, Some(task))?;
        if self.setup.devices.is_empty() {
            return Ok(vec![DeviceInfo {
                kind: DeviceChoice::Cpu,
                name: "Processor".to_owned(),
                repeats_exactly: true,
            }]);
        }
        Ok(self.setup.devices.clone())
    }

    fn runs(&self, project: &ProjectInfo) -> Result<Vec<RunSummary>, CoreFailure> {
        self.enter(CoreMethod::Runs, None)?;
        let state = self.lock();
        let runs = &state.project(&project.folder)?.runs;
        Ok(runs
            .iter()
            .map(|(id, run)| run.summary(id, state.is_running(id)))
            .collect())
    }

    /// The number of its events stands for the files of a run, and a job that plays for its lock.
    fn run_marks(&self, project: &ProjectInfo) -> Result<BTreeMap<RunId, String>, CoreFailure> {
        self.enter(CoreMethod::RunMarks, None)?;
        let state = self.lock();
        let runs = &state.project(&project.folder)?.runs;
        let mark = |(id, run): (&RunId, &FakeRun)| {
            let (events, running) = (run.events.len(), state.is_running(id));
            (id.clone(), format!("{events} {running} {:?}", run.machine))
        };
        Ok(runs.iter().map(mark).collect())
    }

    fn run_detail(&self, project: &ProjectInfo, run: &RunId) -> Result<RunDetail, CoreFailure> {
        self.enter(CoreMethod::RunDetail, None)?;
        let state = self.lock();
        let known = state.project(&project.folder)?.runs.get(run);
        known
            .map(|known| known.detail(run))
            .ok_or_else(|| not_found("run", run))
    }

    fn run_events(
        &self,
        project: &ProjectInfo,
        run: &RunId,
        task: &TaskContext,
        visit: &mut dyn FnMut(&Event),
    ) -> Result<RunLog, CoreFailure> {
        self.enter(CoreMethod::RunEvents, Some(task))?;
        let (events, log) = {
            let state = self.lock();
            let known = state
                .project(&project.folder)?
                .runs
                .get(run)
                .ok_or_else(|| not_found("run", run))?;
            (known.events.clone(), known.detail(run).log)
        };
        for event in &events {
            if task.is_cancelled() {
                return Err(WbError::Cancelled.into());
            }
            visit(event);
        }
        Ok(log)
    }

    fn run_graph(&self, project: &ProjectInfo, run: &RunId) -> Result<Option<Graph>, CoreFailure> {
        self.enter(CoreMethod::RunGraph, None)?;
        let state = self.lock();
        let known = state.project(&project.folder)?.runs.get(run);
        known
            .map(|known| known.graph.clone())
            .ok_or_else(|| not_found("run", run))
    }

    /// The projects of the fake core keep what their runs were made from.
    fn changed_since_run(
        &self,
        project: &ProjectInfo,
        run: &RunId,
        task: &TaskContext,
    ) -> Result<Option<ChangedInput>, CoreFailure> {
        self.enter(CoreMethod::ChangedSinceRun, Some(task))?;
        let state = self.lock();
        let known = state.project(&project.folder)?.runs.get(run);
        known.map(|_| None).ok_or_else(|| not_found("run", run))
    }

    fn start_run(
        &self,
        project: &ProjectInfo,
        recipe: &Recipe,
        confirm_free: bool,
    ) -> Result<JobTicket, CoreFailure> {
        self.enter(CoreMethod::StartRun, None)?;
        self.new_run(project, recipe, confirm_free)
    }

    fn resume_run(
        &self,
        project: &ProjectInfo,
        run: &RunId,
        confirm_free: bool,
    ) -> Result<JobTicket, CoreFailure> {
        self.enter(CoreMethod::ResumeRun, None)?;
        self.refuse_when_read_only(project)?;
        self.continue_run(project, run, confirm_free)
    }

    fn cancel_job(&self, job: JobId) -> Result<(), CoreFailure> {
        self.enter(CoreMethod::CancelJob, None)?;
        self.lock().cancel(job.0)
    }

    fn active_jobs(&self) -> Vec<ActiveJob> {
        let state = self.lock();
        state
            .jobs
            .iter()
            .map(|(id, job)| ActiveJob {
                job: JobId(*id),
                run: job.run.clone(),
                kind: job.kind,
                machine: state
                    .projects
                    .get(&job.project)
                    .and_then(|project| project.runs.get(&job.run))
                    .and_then(|run| run.machine.clone()),
            })
            .collect()
    }

    fn create_variant(
        &self,
        project: &ProjectInfo,
        block: &BlockId,
    ) -> Result<VariantInfo, CoreFailure> {
        self.enter(CoreMethod::CreateVariant, None)?;
        self.refuse_when_read_only(project)?;
        let mut state = self.lock();
        let known = state.project_mut(&project.folder)?;
        let original = self
            .setup
            .blocks
            .iter()
            .chain(&known.variants)
            .find(|info| info.spec.id == *block)
            .cloned()
            .ok_or_else(|| not_found("block", block))?;
        let taken = |id: &BlockId| {
            self.setup
                .blocks
                .iter()
                .chain(&known.variants)
                .any(|info| info.spec.id == *id)
        };
        let mut number = 1_u64;
        let id = loop {
            let candidate = BlockId::new(format!("{block}_variant_{number}"));
            if !taken(&candidate) {
                break candidate;
            }
            number += 1;
        };
        let file = Path::new("blocks").join(format!("{id}.txt"));
        let mut spec = original.spec;
        spec.id = id.clone();
        spec.origin = Some(block.clone());
        known.variants.push(BlockInfo {
            spec,
            texts: original.texts,
            acceptance: original.acceptance,
            file: Some(file.clone()),
            refuses_tokens: original.refuses_tokens,
        });
        known.blocks_mark += 1;
        Ok(VariantInfo {
            block: id,
            origin: block.clone(),
            file,
        })
    }

    fn create_block(
        &self,
        project: &ProjectInfo,
        block: &NewBlock,
    ) -> Result<BlockMade, CoreFailure> {
        self.answer_create_block(project, block)
    }

    fn discard_variant(&self, project: &ProjectInfo, block: &BlockId) -> Result<(), CoreFailure> {
        self.enter(CoreMethod::DiscardVariant, None)?;
        self.refuse_when_read_only(project)?;
        let mut state = self.lock();
        let known = state.project_mut(&project.folder)?;
        if let Some(index) = known
            .variants
            .iter()
            .position(|info| info.spec.id == *block)
        {
            if known.variants[index].spec.origin.is_none() {
                return Err(WbError::NotAVariant {
                    block: block.to_string(),
                }
                .into());
            }
            refuse_while_used(block, &known.graphs, &self.setup.recipes)?;
            known.variants.remove(index);
            known.blocks_mark += 1;
            return Ok(());
        }
        if self.setup.blocks.iter().any(|info| info.spec.id == *block) {
            return Err(WbError::NotAVariant {
                block: block.to_string(),
            }
            .into());
        }
        Err(not_found("block", block))
    }

    fn try_out(
        &self,
        project: &ProjectInfo,
        request: &TryOutRequest,
    ) -> Result<JobTicket, CoreFailure> {
        self.answer_try_out(project, request)
    }

    fn commands(&self) -> Vec<CommandSpec> {
        self.setup.commands.clone()
    }

    fn start_choices(
        &self,
        _project: &ProjectInfo,
        task: &TaskContext,
    ) -> Result<Vec<StartChoice>, CoreFailure> {
        self.answer_start_choices(task)
    }

    fn take_model(
        &self,
        project: &ProjectInfo,
        offer: &ModelOffer,
        task: &TaskContext,
    ) -> Result<ModelInfo, CoreFailure> {
        self.answer_take_model(project, offer, task)
    }

    fn check_recipe(
        &self,
        project: &ProjectInfo,
        recipe: &Recipe,
        task: &TaskContext,
    ) -> Result<RecipeCheck, CoreFailure> {
        self.answer_check_recipe(project, recipe, task)
    }

    fn preference_datasets(
        &self,
        _project: &ProjectInfo,
        task: &TaskContext,
    ) -> Result<Vec<String>, CoreFailure> {
        self.answer_preference_datasets(task)
    }

    fn describe_preferences(
        &self,
        _project: &ProjectInfo,
        dataset: &str,
        task: &TaskContext,
    ) -> Result<PreferenceInfo, CoreFailure> {
        self.answer_describe_preferences(dataset, task)
    }

    fn export_run(
        &self,
        project: &ProjectInfo,
        run: &RunId,
        folder: &Path,
        choice: &ExportChoice,
        task: &TaskContext,
    ) -> Result<ExportInfo, CoreFailure> {
        self.answer_export_run(project, run, folder, choice, task)
    }

    fn parse_seeds(&self, text: &str) -> Result<Vec<u64>, CoreFailure> {
        self.answer_parse_seeds(text)
    }

    fn create_seed_group(
        &self,
        project: &ProjectInfo,
        recipe: &Recipe,
        seeds: &[u64],
        task: &TaskContext,
    ) -> Result<SeedGroupInfo, CoreFailure> {
        self.answer_create_seed_group(project, recipe, seeds, task)
    }

    fn next_seed_group_run(
        &self,
        project: &ProjectInfo,
        group: &SeedGroupId,
        confirm_free: bool,
    ) -> Result<Option<SeedGroupRun>, CoreFailure> {
        self.answer_next_seed_group_run(project, group, confirm_free)
    }

    fn seed_groups(
        &self,
        _project: &ProjectInfo,
        task: &TaskContext,
    ) -> Result<Vec<SeedGroupId>, CoreFailure> {
        self.answer_seed_groups(task)
    }

    fn seed_group(
        &self,
        project: &ProjectInfo,
        group: &SeedGroupId,
        task: &TaskContext,
    ) -> Result<SeedGroupInfo, CoreFailure> {
        self.answer_seed_group(project, group, task)
    }

    fn evaluate_run(
        &self,
        project: &ProjectInfo,
        run: &RunId,
        choice: &EvaluationChoice,
        task: &TaskContext,
    ) -> Result<EvaluationInfo, CoreFailure> {
        self.answer_evaluate_run(project, run, choice, task)
    }

    fn unusable_datasets(
        &self,
        project: &ProjectInfo,
        task: &TaskContext,
    ) -> Result<UnusableDatasets, CoreFailure> {
        self.answer_unusable_datasets(project, task)
    }

    fn dataset_use(
        &self,
        project: &ProjectInfo,
        dataset: &str,
        task: &TaskContext,
    ) -> Result<DatasetUse, CoreFailure> {
        self.answer_dataset_use(project, dataset, task)
    }

    fn remove_dataset(
        &self,
        project: &ProjectInfo,
        dataset: &str,
        task: &TaskContext,
    ) -> Result<u64, CoreFailure> {
        self.answer_remove_dataset(project, dataset, task)
    }

    fn run_use(
        &self,
        project: &ProjectInfo,
        runs: &[RunId],
        task: &TaskContext,
    ) -> Result<RunUse, CoreFailure> {
        self.answer_run_use(project, runs, task)
    }

    fn remove_run(
        &self,
        project: &ProjectInfo,
        run: &RunId,
        task: &TaskContext,
    ) -> Result<RunRemoval, CoreFailure> {
        self.answer_remove_run(project, run, task)
    }

    fn spare_checkpoints(
        &self,
        project: &ProjectInfo,
        run: &RunId,
        needed: Option<u64>,
        task: &TaskContext,
    ) -> Result<SpareCheckpoints, CoreFailure> {
        self.answer_spare_checkpoints(project, run, needed, task)
    }

    fn remove_spare_checkpoints(
        &self,
        project: &ProjectInfo,
        run: &RunId,
        files: &[String],
        task: &TaskContext,
    ) -> Result<RunRemoval, CoreFailure> {
        self.answer_remove_spare_checkpoints(project, run, files, task)
    }

    fn media_datasets(
        &self,
        _project: &ProjectInfo,
        task: &TaskContext,
    ) -> Result<MediaDatasets, CoreFailure> {
        self.answer_media_datasets(task)
    }

    fn inspect_media(
        &self,
        project: &ProjectInfo,
        _folder: &Path,
        _depth: Option<usize>,
        task: &TaskContext,
    ) -> Result<MediaFolder, CoreFailure> {
        self.answer_inspect_media(project, task)
    }

    fn import_media(
        &self,
        project: &ProjectInfo,
        folder: &Path,
        choice: &MediaChoice,
        task: &TaskContext,
    ) -> Result<MediaImportInfo, CoreFailure> {
        self.answer_import_media(project, folder, choice, task)
    }

    fn describe_media(
        &self,
        _project: &ProjectInfo,
        dataset: &str,
        task: &TaskContext,
    ) -> Result<MediaDescription, CoreFailure> {
        self.answer_describe_media(dataset, task)
    }

    fn check_media(
        &self,
        _project: &ProjectInfo,
        dataset: &str,
        task: &TaskContext,
    ) -> Result<MediaCheckInfo, CoreFailure> {
        self.answer_check_media(dataset, task)
    }

    fn remove_media(
        &self,
        project: &ProjectInfo,
        dataset: &str,
        task: &TaskContext,
    ) -> Result<u64, CoreFailure> {
        self.answer_remove_media(project, dataset, task)
    }

    fn remove_media_leftovers(
        &self,
        project: &ProjectInfo,
        dataset: &str,
        task: &TaskContext,
    ) -> Result<u64, CoreFailure> {
        self.answer_remove_media_leftovers(project, dataset, task)
    }

    fn try_out_model(
        &self,
        project: &ProjectInfo,
        run: &RunId,
        task: &TaskContext,
    ) -> Result<TryOutModel, CoreFailure> {
        self.answer_try_out_model(project, run, task)
    }

    fn blocks_mark(&self, project: &ProjectInfo) -> Result<String, CoreFailure> {
        self.answer_blocks_mark(project)
    }

    fn accept_edited_blocks(
        &self,
        project: &ProjectInfo,
        task: &TaskContext,
    ) -> Result<Vec<BlockId>, CoreFailure> {
        self.answer_accept_edited_blocks(project, task)
    }

    fn variant_changes(
        &self,
        project: &ProjectInfo,
        block: &BlockId,
    ) -> Result<VariantDifference, CoreFailure> {
        self.answer_variant_changes(project, block)
    }

    fn agents(&self, project: &ProjectInfo, task: &TaskContext) -> Result<AgentsInfo, CoreFailure> {
        self.answer_agents(project, task)
    }

    fn waiting_agent_proposals(&self, project: &ProjectInfo) -> Result<Option<usize>, CoreFailure> {
        self.answer_waiting_agent_proposals(project)
    }

    fn broken_off_agent_changes(&self, project: &ProjectInfo) -> Result<usize, CoreFailure> {
        self.answer_broken_off_agent_changes(project)
    }

    fn open_to_agents(
        &self,
        project: &ProjectInfo,
        shown: Option<&BTreeSet<AgentRelease>>,
        released: &BTreeSet<AgentRelease>,
        task: &TaskContext,
    ) -> Result<(), CoreFailure> {
        self.answer_open_to_agents(project, shown, released, task)
    }

    fn close_to_agents(
        &self,
        project: &ProjectInfo,
        task: &TaskContext,
    ) -> Result<(), CoreFailure> {
        self.answer_close_to_agents(project, task)
    }

    fn accept_agent_proposal(
        &self,
        project: &ProjectInfo,
        id: &str,
        sha256: &str,
        task: &TaskContext,
    ) -> Result<String, CoreFailure> {
        self.answer_accept_agent_proposal(project, id, sha256, task)
    }

    fn reject_agent_proposal(
        &self,
        project: &ProjectInfo,
        id: &str,
        sha256: Option<&str>,
        task: &TaskContext,
    ) -> Result<(), CoreFailure> {
        self.answer_reject_agent_proposal(project, id, sha256, task)
    }

    fn undo_agent_change(
        &self,
        project: &ProjectInfo,
        id: &str,
        sha256: &str,
        task: &TaskContext,
    ) -> Result<(), CoreFailure> {
        self.answer_undo_agent_change(project, id, sha256, task)
    }

    fn look_at_old_project(
        &self,
        folder: &Path,
        task: &TaskContext,
    ) -> Result<OldProject, CoreFailure> {
        self.answer_look_at_old_project(folder, task)
    }

    fn check_new_folder(&self, _old: &OldProject, new: &Path) -> Result<NewFolder, CoreFailure> {
        self.answer_check_new_folder(new)
    }

    fn take_over_project(
        &self,
        old: &OldProject,
        new: &Path,
        name: &str,
        task: &TaskContext,
    ) -> Result<OldProjectTaken, CoreFailure> {
        self.answer_take_over_project(old, new, name, task)
    }

    fn why_no_project(&self, _folder: &Path) -> Result<NoProject, CoreFailure> {
        self.answer_why_no_project()
    }

    fn machines(&self, task: &TaskContext) -> Result<Vec<MachineInfo>, CoreFailure> {
        self.answer_machines(task)
    }

    fn add_machine(&self, connection: &MachineConnection) -> Result<(), CoreFailure> {
        self.answer_add_machine(connection)
    }

    fn change_machine(&self, connection: &MachineConnection) -> Result<(), CoreFailure> {
        self.answer_change_machine(connection)
    }

    fn remove_machine(&self, name: &str) -> Result<(), CoreFailure> {
        self.answer_remove_machine(name)
    }

    fn check_machine(&self, name: &str, task: &TaskContext) -> Result<MachineInfo, CoreFailure> {
        self.answer_check_machine(name, task)
    }

    fn files_to_send(
        &self,
        _project: &ProjectInfo,
        _recipe: &Recipe,
        task: &TaskContext,
    ) -> Result<Vec<SentFile>, CoreFailure> {
        self.answer_files_to_send(task)
    }

    fn start_run_on(
        &self,
        project: &ProjectInfo,
        recipe: &Recipe,
        confirm_free: bool,
        agreed: &AgreedStart,
    ) -> Result<JobTicket, CoreFailure> {
        self.answer_start_run_on(project, recipe, confirm_free, agreed)
    }

    fn reconnect_run(
        &self,
        project: &ProjectInfo,
        run: &RunId,
        same_machine: bool,
    ) -> Result<JobTicket, CoreFailure> {
        self.answer_reconnect_run(project, run, same_machine)
    }

    fn give_up_run(&self, project: &ProjectInfo, run: &RunId) -> Result<String, CoreFailure> {
        self.answer_give_up_run(project, run)
    }

    fn leave_job(&self, job: JobId) -> Result<bool, CoreFailure> {
        self.enter(CoreMethod::LeaveJob, None)?;
        self.lock().leave(job.0)
    }

    fn save_recipe(
        &self,
        project: &ProjectInfo,
        path: &str,
        recipe: &Recipe,
        base: &GraphBase,
    ) -> Result<String, CoreFailure> {
        self.enter(CoreMethod::SaveRecipe, None)?;
        self.refuse_when_read_only(project)?;
        let fingerprint = recipe.fingerprint()?;
        let mut state = self.lock();
        let known = state.project_mut(&project.folder)?;
        if let Some(found) = known.recipes.get(path) {
            let found = found.fingerprint()?;
            let mine = match base {
                GraphBase::New => false,
                GraphBase::Read(read) => *read == found,
                GraphBase::Any => true,
            };
            if !mine && found != fingerprint {
                return Err(CoreFailure::recipe_changed(path));
            }
        }
        known.put_recipe(path, recipe.clone());
        Ok(fingerprint)
    }
}
