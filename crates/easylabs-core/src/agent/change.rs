//! The changes an agent may propose: a graph file or a recipe file as it is to be, whole.
//!
//! A proposal carries the change as data ([`Change::data`]). It is read again, with every
//! check of the format and the limits in effect, when it is shown and when it is accepted
//! ([`Change::of`]): a proposal may have come with a project from elsewhere.

use super::AgentError;
use crate::{
    CoreError,
    graph_files::{graph_bytes, graph_name},
    project_write::{check_json_size, name_in},
};
use easylabs_ir::{Graph, JsonFile, Limits, Recipe};
use easylabs_mcp::Proposal;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// The folder of the recipes and the end of their names.
const RECIPES: (&str, &str) = ("recipes", ".json");

/// What a proposal changes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Target {
    /// A graph file, `graphs/<name>.json`.
    Graph,
    /// A recipe file, `recipes/<name>.json`.
    Recipe,
}

/// The change as a proposal holds it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
enum Data {
    /// The graph file `file` is to hold `content`.
    WriteGraph { file: String, content: Value },
    /// The recipe file `file` is to hold `content`.
    WriteRecipe { file: String, content: Value },
}

/// A change that passed every check: `file` is to hold `bytes`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Change {
    pub(super) target: Target,
    /// The file, relative to the project.
    pub(super) file: String,
    /// What it is to hold, as the core writes such a file.
    pub(super) bytes: Vec<u8>,
}

impl Change {
    /// The change that lets the file `file` of the kind `target` hold what `content` says.
    /// The content keeps `limits` and can be read again.
    pub(super) fn new(
        target: Target,
        file: &str,
        content: &[u8],
        limits: &Limits,
    ) -> Result<Self, CoreError> {
        target.check_name(file, limits)?;
        Ok(Self {
            target,
            file: file.to_owned(),
            bytes: target.written(file, content, limits)?,
        })
    }

    /// The change `proposal` asks for, if it is one EasyLabs makes: of one file, the one the
    /// proposal refers to.
    pub(super) fn of(proposal: &Proposal, limits: &Limits) -> Result<Self, CoreError> {
        let other = |reason: String| CoreError::Agent(AgentError::OtherChange { reason });
        let data: Data = serde_json::from_value(proposal.change().clone())
            .map_err(|error| other(error.to_string()))?;
        let (target, file, content) = match data {
            Data::WriteGraph { file, content } => (Target::Graph, file, content),
            Data::WriteRecipe { file, content } => (Target::Recipe, file, content),
        };
        if proposal.base().len() != 1 || proposal.base()[0].path != file {
            return Err(other(
                "it writes another file than the one it refers to".to_owned(),
            ));
        }
        let content = serde_json::to_vec(&content).map_err(|error| other(error.to_string()))?;
        Self::new(target, &file, &content, limits)
    }

    /// The change as a proposal holds it.
    pub(super) fn data(&self) -> Result<Value, CoreError> {
        let failed = |reason: String| CoreError::Agent(AgentError::OtherChange { reason });
        let content = easylabs_ir::parse(&self.bytes).map_err(|error| failed(error.to_string()))?;
        let file = self.file.clone();
        serde_json::to_value(match self.target {
            Target::Graph => Data::WriteGraph { file, content },
            Target::Recipe => Data::WriteRecipe { file, content },
        })
        .map_err(|error| failed(error.to_string()))
    }
}

impl Target {
    /// Refuses a file that is not of this kind by its path.
    pub(super) fn check_name(self, file: &str, limits: &Limits) -> Result<(), CoreError> {
        match self {
            Self::Graph => graph_name(file, limits).map(drop),
            Self::Recipe => name_in(file, RECIPES.0, RECIPES.1, limits).map(drop),
        }
    }

    /// Refuses `content` if it does not have the form of such a file. Whether a graph can be
    /// built is not asked: one with a fault can still be read.
    pub(super) fn check_form(self, content: &[u8]) -> Result<(), CoreError> {
        match self {
            Self::Graph => Graph::from_json(content).map(drop)?,
            Self::Recipe => Recipe::from_json(content).map(drop)?,
        }
        Ok(())
    }

    /// `content` as the core writes it to the file `file` of this kind: read, checked against
    /// `limits` and written in the one form of such a file, so that spacing and the order of
    /// keys make no difference.
    pub(super) fn written(
        self,
        file: &str,
        content: &[u8],
        limits: &Limits,
    ) -> Result<Vec<u8>, CoreError> {
        match self {
            Self::Graph => graph_bytes(&Graph::from_json(content)?, file, limits),
            Self::Recipe => {
                let recipe = Recipe::from_json(content)?;
                recipe.check(limits)?;
                let bytes = recipe.to_json()?;
                check_json_size(&bytes, file, limits)?;
                Ok(bytes)
            }
        }
    }
}
