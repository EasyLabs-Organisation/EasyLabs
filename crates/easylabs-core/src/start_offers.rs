//! Everything a new run of a project could start from: its runs with their checkpoints and
//! its models, also those that cannot be chosen now, each with the reason.

use crate::{
    CoreError, Project, RunState, StartError,
    project_write::json_bytes,
    runs::{self, assess},
    service::Core,
    start,
    text::shown,
};
use easylabs_ir::{
    DatasetFormat, DatasetManifest, Event, JsonFile, LockedModel, Recipe, SafetyProfile,
    StartWeights, read_in_project,
};

/// What a run learned from, if it was ready token ids: numbers whose meaning only the one
/// who made them knows. A model that learned them reads text only if they were its bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LearnedIds {
    /// The run that learned them.
    pub run_id: String,
    /// The name of its dataset.
    pub dataset: String,
}

/// A run of the project, as something a new run could start from.
#[derive(Debug, Clone, PartialEq)]
pub struct RunOffer {
    /// The name of the run.
    pub run_id: String,
    /// When it was made; none if its record cannot be read.
    pub created_utc: Option<String>,
    /// The graph file its recipe names; none if the recipe cannot be read.
    pub graph: Option<String>,
    /// The steps it has a checkpoint of, in rising order, without those that were removed to free
    /// their space.
    pub steps: Vec<u64>,
    /// The loss of its last step, if it has one.
    pub last_loss: Option<f64>,
    /// The nearest run that learned ready token ids: this one or one its weights came from.
    /// Looked for only where a run can start from it now.
    pub token_ids: Option<LearnedIds>,
    /// Why a run cannot start from it now, if it cannot.
    pub blocked: Option<CoreError>,
}

/// A model of the project, as something a new run could start from.
#[derive(Debug, Clone, PartialEq)]
pub struct ModelOffer {
    /// The model, as `models.lock.toml` lists it.
    pub model: LockedModel,
    /// Why a run cannot start from it now, if it cannot.
    pub blocked: Option<CoreError>,
}

/// What a new run of a project could start from.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct StartOffers {
    /// The runs of the project, the newest last.
    pub runs: Vec<RunOffer>,
    /// The models of the project, in the order of its list.
    pub models: Vec<ModelOffer>,
}

impl Core {
    /// Everything a new run of `project` could start from. Once `cancelled` says so, the
    /// call ends with what it has found.
    ///
    /// An offer that is not blocked can still be refused when a run starts: whether the
    /// graph of the new run fits, and whether the files are the recorded ones, is checked
    /// then. Here no weight is read.
    pub fn start_offers(
        &self,
        project: &Project,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<StartOffers, CoreError> {
        let mut offers = StartOffers::default();
        let names = runs::run_names(&project.folder, &project.limits);
        for run_id in names.map_err(self.within(project))? {
            if cancelled() {
                return Ok(offers);
            }
            offers.runs.extend(self.run_offer(project, &run_id));
        }
        let profile = project
            .effective
            .profile()
            .unwrap_or(SafetyProfile::Learning);
        for model in self.models(project)? {
            let blocked = start::usable(profile, &model)
                .err()
                .map(|error| self.within(project)(error.into()));
            offers.models.push(ModelOffer { model, blocked });
        }
        Ok(offers)
    }

    /// The nearest run that learned ready token ids, if `recipe` lets the model of a run go on
    /// from there with plain text: that is no error, since the ids may have been bytes, but
    /// otherwise the model learns nonsense and nothing else says so.
    ///
    /// What cannot be read says nothing here; the check and the start of the run refuse it.
    pub fn ids_before_text(&self, project: &Project, recipe: &Recipe) -> Option<LearnedIds> {
        let Some(StartWeights::Run { run, .. }) = &recipe.start else {
            return None;
        };
        if recipe.preference.is_some() {
            return None;
        }
        let limits = &project.limits;
        let bytes = read_in_project(
            &project.folder,
            &recipe.data,
            limits.graph.max_text_bytes,
            json_bytes(limits),
        );
        let dataset = DatasetManifest::from_json(&bytes.ok()?).ok()?;
        if dataset.format != DatasetFormat::Text {
            return None;
        }
        learned_ids(project, run)
    }

    /// The run `run_id` as an offer; none for a folder that holds no run yet.
    fn run_offer(&self, project: &Project, run_id: &str) -> Option<RunOffer> {
        let mut steps = Vec::new();
        let (root, limits) = (&project.folder, &project.limits);
        let assessed = assess(root, run_id, limits, &mut |event| {
            if let Event::Checkpoint { step, .. } = event
                && runs::is_there(root, run_id, limits, event)
            {
                steps.push(*step);
            }
        });
        let run = || run_id.to_owned();
        let offer = match assessed {
            Err(CoreError::UnknownRun { .. }) => return None,
            Err(error) => RunOffer {
                run_id: run(),
                created_utc: None,
                graph: None,
                // Nothing of a damaged run counts, its checkpoints neither.
                steps: Vec::new(),
                last_loss: None,
                token_ids: None,
                blocked: Some(self.within(project)(error)),
            },
            Ok(assessed) => {
                let blocked = if assessed.state == RunState::Running {
                    Some(CoreError::RunBusy { run: run() })
                } else if assessed.recipe.adapter.is_some() {
                    Some(StartError::AdapterRun { run: run() }.into())
                } else if steps.is_empty() {
                    Some(StartError::NoCheckpoint { run: run() }.into())
                } else {
                    None
                };
                let token_ids = if blocked.is_none() {
                    learned_ids(project, run_id)
                } else {
                    None
                };
                RunOffer {
                    run_id: run(),
                    created_utc: Some(shown(&assessed.manifest.created_utc)),
                    graph: Some(shown(&assessed.recipe.graph)),
                    steps,
                    last_loss: assessed.log.last_loss.map(|(_, loss)| loss),
                    token_ids,
                    blocked,
                }
            }
        };
        Some(offer)
    }
}

/// The nearest run that learned ready token ids, from `run_id` back over the runs its
/// weights came from. A list of models that cannot be read says nothing here; it is an
/// error of its own where the models are offered.
fn learned_ids(project: &Project, run_id: &str) -> Option<LearnedIds> {
    let start = StartWeights::Run {
        run: run_id.to_owned(),
        step: None,
    };
    let (run_id, dataset) = start::ancestry(project, Some(&start)).ok()?.token_ids?;
    Some(LearnedIds {
        run_id,
        dataset: shown(&dataset),
    })
}
