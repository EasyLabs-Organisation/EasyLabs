//! What a run can start from: the checkpoints of the runs of a project and the models taken
//! into it.

use crate::{CoreFailure, RunId};
use easylabs_ir::StartWeights;
use std::path::PathBuf;

/// Something the weights of a new run can come from, as the core offers it.
///
/// Also what cannot be chosen now is offered, with the reason in
/// [`blocked`](Self::blocked), so that the window can say why instead of hiding it.
#[derive(Debug, Clone, PartialEq)]
pub struct StartChoice {
    /// The run or the model.
    pub origin: StartOrigin,
    /// Why it cannot be chosen now: a run without a checkpoint, a damaged run or one that is
    /// still computing, a model under a profile that does not allow it. None if it can.
    pub blocked: Option<CoreFailure>,
}

/// Where the weights of a [`StartChoice`] come from.
#[derive(Debug, Clone, PartialEq)]
pub enum StartOrigin {
    /// Another run of the project.
    Run {
        /// The run.
        run: RunId,
        /// When it was created, if its manifest says so.
        created_utc: Option<String>,
        /// The graph file it trained, if its recipe can be read. The recipe of the new run
        /// needs a graph with the same content.
        graph: Option<String>,
        /// The steps it has a checkpoint of, in rising order; the last one is what a start
        /// without a step means.
        steps: Vec<u64>,
        /// The loss of its last step, if it has one.
        last_loss: Option<f64>,
        /// The nearest run that learned ready token ids: this one or one its weights came
        /// from. Only of a run that can be chosen.
        token_ids: Option<LearnedIds>,
    },
    /// A model listed in `models.lock.toml` of the project.
    Model(ModelInfo),
}

/// What a run learned from, if it was ready token ids: numbers whose meaning only the one
/// who made them knows. A model that learned them reads text only if they were its bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LearnedIds {
    /// The run that learned them.
    pub run: RunId,
    /// The name of its dataset.
    pub dataset: String,
}

impl StartChoice {
    /// Whether it can be chosen now.
    pub fn is_open(&self) -> bool {
        self.blocked.is_none()
    }
}

impl StartOrigin {
    /// What a recipe says to start from here ([`Recipe::start`](easylabs_ir::Recipe::start)).
    /// `step` names a checkpoint of a run, none the last one; a model has no steps.
    pub fn weights(&self, step: Option<u64>) -> StartWeights {
        match self {
            Self::Run { run, .. } => StartWeights::Run {
                run: run.as_str().to_owned(),
                step,
            },
            Self::Model(model) => StartWeights::Model {
                name: model.name.clone(),
            },
        }
    }

    /// Whether `start`, as a recipe says it, means this one, whatever the step.
    pub fn is_meant_by(&self, start: &StartWeights) -> bool {
        match (self, start) {
            (Self::Run { run, .. }, StartWeights::Run { run: wanted, .. }) => {
                run.as_str() == wanted
            }
            (Self::Model(model), StartWeights::Model { name }) => model.name == *name,
            (Self::Run { .. }, StartWeights::Model { .. })
            | (Self::Model(_), StartWeights::Run { .. }) => false,
        }
    }
}

/// A model the library installed on this computer, to be taken into a project. Everything
/// in it is already here: taking a model downloads nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelOffer {
    /// The id of the entry in the catalog of the library.
    pub entry: String,
    /// What the project is to call the model: the id of the entry, unless another model of the
    /// project has that name.
    pub name: String,
    /// The version of the entry that is installed.
    pub version: String,
    /// The folder its files were installed in.
    pub folder: PathBuf,
}

/// A model of the project, as `models.lock.toml` lists it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelInfo {
    /// The name the project uses for it.
    pub name: String,
    /// Where it came from.
    pub source: String,
    /// The revision that was taken.
    pub revision: String,
    /// The size of its files together, in bytes.
    pub bytes: u64,
}
