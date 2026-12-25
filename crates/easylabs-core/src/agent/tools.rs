//! The tools an agent is offered, and what each hands out.
//!
//! None of them computes, starts a worker or changes a file of the project: the blocks of a
//! project are read and never compiled, and a proposal is stored by the server beside the
//! project's own files, for a person to decide on. Before every call the tool asks whether
//! the project is still open to agents, so that closing it, or taking a release back, holds
//! from the next call on, also in a session that goes on.
//!
//! What lies beyond descriptions and figures has a tool of its own that declares it
//! ([`ToolHandler::reveals`]): the lines of an event log ([`AgentRelease::RunLogs`]) and the
//! entries of a dataset ([`AgentRelease::DatasetSamples`]). The other tools name a failure of
//! a run by its code and leave out its message, which is a line of the log, and of a damaged
//! log they name the line and the code, never what the line says.

use super::{
    AgentRelease,
    change::{Change, Target},
    compared,
};
use crate::{
    Core, CoreError, KnownFolders, Project, RunState, RunSummary,
    own_blocks::is_description,
    project::list,
    project_blocks::{BLOCK_SUFFIX, BLOCKS_FOLDER},
    text::MAX_SHOWN_BYTES,
};
use easylabs_api::{ArgumentKind, ArgumentSpec, CommandLevel, CommandSpec};
use easylabs_blocks::MANIFEST_SUFFIX;
use easylabs_ir::{BlockId, Event, Language, fingerprint, printable};
use easylabs_mcp::{
    AccessError, Disclosure, ProposalDraft, ProposalTarget, ToolError, ToolHandler, ToolOutcome,
    ToolRequest,
};
use easylabs_std::Library;
use serde_json::{Map, Value, json};
use std::{collections::VecDeque, path::PathBuf};

/// The most runs one answer lists, the newest ones.
const MOST_RUNS: usize = 100;
/// How many lines of a log an answer holds if the agent does not say, and at most.
const LOG_LINES: (usize, usize) = (50, 500);
/// How many entries of a dataset an answer holds if the agent does not say, and at most.
const SAMPLES: (usize, usize) = (5, 50);

/// The tools there are.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Tool {
    DescribeProject,
    ReadGraph,
    ReadRecipe,
    ListRuns,
    ReadRun,
    CompareRuns,
    ListBlocks,
    ReadBlock,
    ReadRunLog,
    ReadSamples,
    ProposeGraph,
    ProposeRecipe,
}

impl Tool {
    /// Every tool.
    pub(super) const ALL: [Tool; 12] = [
        Self::DescribeProject,
        Self::ReadGraph,
        Self::ReadRecipe,
        Self::ListRuns,
        Self::ReadRun,
        Self::CompareRuns,
        Self::ListBlocks,
        Self::ReadBlock,
        Self::ReadRunLog,
        Self::ReadSamples,
        Self::ProposeGraph,
        Self::ProposeRecipe,
    ];

    /// The kind of content the tool hands out beyond descriptions and figures.
    fn release(self) -> Option<AgentRelease> {
        match self {
            Self::ReadRunLog => Some(AgentRelease::RunLogs),
            Self::ReadSamples => Some(AgentRelease::DatasetSamples),
            _ => None,
        }
    }

    /// The description of the tool, as an agent reads it.
    pub(super) fn spec(self) -> CommandSpec {
        use ArgumentKind::{Count, Path, Text};
        let (id, title, summary, arguments) = match self {
            Self::DescribeProject => (
                "describe_project",
                "Describe project",
                "Names the project and its safety profile, and lists its graphs, recipes, \
                 datasets and own blocks. Start here.",
                Vec::new(),
            ),
            Self::ReadGraph => (
                "read_graph",
                "Read graph",
                "Reads a graph: its nodes with their blocks, parameters and inputs, and the \
                 SHA-256 of the file, which a proposal needs.",
                vec![argument("graph", Path, true, "The graph file.")],
            ),
            Self::ReadRecipe => (
                "read_recipe",
                "Read recipe",
                "Reads a recipe: what is trained, on what and how, and the SHA-256 of the \
                 file, which a proposal needs.",
                vec![argument("recipe", Path, true, "The recipe file.")],
            ),
            Self::ListRuns => (
                "list_runs",
                "List runs",
                "Lists the runs of the project, the newest last, with their state, steps and \
                 last loss.",
                Vec::new(),
            ),
            Self::ReadRun => (
                "read_run",
                "Read run",
                "Reads one run: its state and figures, the recipe it was computed with, and \
                 its loss over the steps.",
                vec![argument("run", Text, true, "The name of the run.")],
            ),
            Self::CompareRuns => (
                "compare_runs",
                "Compare runs",
                "Says what differs between two runs and what their losses show, with how \
                 certain that is.",
                vec![
                    argument("run", Text, true, "The name of one run."),
                    argument("other", Text, true, "The name of the other run."),
                ],
            ),
            Self::ListBlocks => (
                "list_blocks",
                "List blocks",
                "Lists the blocks a graph or a recipe can use: those that come with EasyLabs, \
                 and the project's own.",
                Vec::new(),
            ),
            Self::ReadBlock => (
                "read_block",
                "Read block",
                "Explains a block that comes with EasyLabs, with its inputs, outputs and \
                 parameters, or reads the source of one of the project's own.",
                vec![argument("block", Text, true, "The id of the block.")],
            ),
            Self::ReadRunLog => (
                "read_run_log",
                "Read run log",
                "Reads the last events of the log of a run, with the message of a failure.",
                vec![
                    argument("run", Text, true, "The name of the run."),
                    argument(
                        "last",
                        Count,
                        false,
                        "How many events, at most 500; 50 if none is given.",
                    ),
                ],
            ),
            Self::ReadSamples => (
                "read_samples",
                "Read samples",
                "Reads the first entries of a split of a dataset.",
                vec![
                    argument("dataset", Text, true, "The name of the dataset."),
                    argument("split", Text, true, "The name of the split, such as train."),
                    argument(
                        "count",
                        Count,
                        false,
                        "How many entries, at most 50; 5 if none is given.",
                    ),
                ],
            ),
            Self::ProposeGraph => (
                "propose_graph",
                "Propose graph",
                "Proposes a new graph, or another content of a graph file.",
                proposal_arguments("graph", "The graph file, graphs/<name>.json."),
            ),
            Self::ProposeRecipe => (
                "propose_recipe",
                "Propose recipe",
                "Proposes a new recipe, or another content of a recipe file.",
                proposal_arguments("recipe", "The recipe file, recipes/<name>.json."),
            ),
        };
        CommandSpec {
            id: id.to_owned(),
            level: match self {
                Self::ProposeGraph | Self::ProposeRecipe => CommandLevel::Propose,
                _ => CommandLevel::Read,
            },
            title: title.to_owned(),
            summary: summary.to_owned(),
            arguments,
        }
    }
}

fn argument(name: &str, kind: ArgumentKind, required: bool, summary: &str) -> ArgumentSpec {
    ArgumentSpec {
        name: name.to_owned(),
        kind,
        required,
        summary: summary.to_owned(),
    }
}

/// The arguments of a tool that proposes the content of a file, whose path is the argument
/// `file`.
fn proposal_arguments(file: &str, summary: &str) -> Vec<ArgumentSpec> {
    vec![
        argument(file, ArgumentKind::Path, true, summary),
        argument(
            "content",
            ArgumentKind::Text,
            true,
            "The whole content the file is to have, as JSON.",
        ),
        argument(
            "summary",
            ArgumentKind::Text,
            true,
            "One sentence for the person who decides: what changes, and why.",
        ),
        argument(
            "expected_sha256",
            ArgumentKind::Text,
            false,
            "The SHA-256 of the file as it was read; needed if the file exists.",
        ),
    ]
}

/// One tool, for the project in `folder`.
pub(super) struct AgentTool<'c> {
    pub(super) core: &'c Core,
    /// The project folder, resolved by the file system.
    pub(super) folder: PathBuf,
    pub(super) tool: Tool,
}

impl ToolHandler for AgentTool<'_> {
    fn reveals(&self) -> &[Disclosure] {
        match self.tool.release() {
            Some(AgentRelease::RunLogs) => &[Disclosure::LogText],
            Some(AgentRelease::DatasetSamples) => &[Disclosure::DatasetSamples],
            None => &[],
        }
    }

    fn report_members(&self) -> Option<&[&str]> {
        let members: &[&str] = match self.tool {
            Tool::DescribeProject => {
                &["name", "profile", "graphs", "recipes", "datasets", "blocks"]
            }
            Tool::ReadGraph => &["file", "sha256", "graph"],
            Tool::ReadRecipe => &["file", "sha256", "recipe"],
            Tool::ListRuns => &["runs", "more"],
            Tool::ReadRun => &["run", "device", "engine", "seed", "recipe", "losses"],
            Tool::CompareRuns => &["differences", "report"],
            Tool::ListBlocks => &["built_in", "own"],
            Tool::ReadBlock => &["block", "explanation", "file", "source"],
            Tool::ReadRunLog => &["run", "events", "recorded"],
            Tool::ReadSamples => &["dataset", "split", "entries", "total"],
            Tool::ProposeGraph | Tool::ProposeRecipe => &[],
        };
        Some(members)
    }

    fn call(&self, request: &ToolRequest<'_>) -> Result<ToolOutcome, ToolError> {
        // Read again for every call: the person may have closed the project meanwhile.
        let project = self
            .core
            .agents_project(&self.folder)
            .map_err(|error| self.told_here(error))?;
        let released = self.core.released_to_agents(&project).map_err(told)?;
        if self
            .tool
            .release()
            .is_some_and(|kind| !released.contains(&kind))
        {
            return Err(refused(
                "what this tool hands out is no longer released to agents in this project",
            ));
        }
        let text = |name: &str| request.arguments.text(name).unwrap_or_default();
        match self.tool {
            Tool::DescribeProject => self.describe_project(&project),
            Tool::ReadGraph => read_file(request, &project, "graph", Target::Graph),
            Tool::ReadRecipe => read_file(request, &project, "recipe", Target::Recipe),
            Tool::ListRuns => self.list_runs(&project),
            Tool::ReadRun => self.read_run(&project, text("run")),
            Tool::CompareRuns => {
                compared::compare(self.core, &project, text("run"), text("other")).and_then(report)
            }
            Tool::ListBlocks => self.list_blocks(&project),
            Tool::ReadBlock => self.read_block(&project, text("block")),
            Tool::ReadRunLog => {
                let last = count(request, "last", LOG_LINES);
                self.read_run_log(&project, text("run"), last)
            }
            Tool::ReadSamples => {
                let entries = count(request, "count", SAMPLES);
                self.read_samples(&project, text("dataset"), text("split"), entries)
            }
            Tool::ProposeGraph => self.propose(request, &project, "graph", Target::Graph),
            Tool::ProposeRecipe => self.propose(request, &project, "recipe", Target::Recipe),
        }
    }
}

/// `error` as an agent is told it: its message, which names no folder of the machine, and its
/// code.
pub(super) fn told(error: CoreError) -> ToolError {
    ToolError::Failed {
        message: format!("{error} ({})", error.code()),
    }
}

/// `error` about a run as an agent is told it by a tool that hands out figures only: a
/// damaged event log is named by the line and the code, never by what the line says.
pub(super) fn told_of_run(error: CoreError) -> ToolError {
    match error.log_damage() {
        Some(damage) => ToolError::Failed {
            message: format!("{damage} ({})", error.code()),
        },
        None => told(error),
    }
}

/// A refusal in the words of a tool.
fn refused(message: impl Into<String>) -> ToolError {
    ToolError::Failed {
        message: message.into(),
    }
}

/// The report whose members are those of `value`, an object.
pub(super) fn report(value: Value) -> Result<ToolOutcome, ToolError> {
    match value {
        Value::Object(members) => Ok(ToolOutcome::Report(members)),
        _ => Err(refused("the answer could not be put together")),
    }
}

/// The count argument `name`: `(usual, most)` say how many without one, and at most.
fn count(request: &ToolRequest<'_>, name: &str, (usual, most): (usize, usize)) -> usize {
    request.arguments.count(name).map_or(usual, |count| {
        usize::try_from(count).unwrap_or(usize::MAX).min(most)
    })
}

/// The path argument `name`, checked to name a file of the kind `target`.
fn file_of<'r>(
    request: &ToolRequest<'r>,
    project: &Project,
    name: &str,
    target: Target,
) -> Result<&'r str, ToolError> {
    let file = request
        .arguments
        .path(name)
        .ok_or_else(|| refused("the file is missing"))?
        .relative();
    target.check_name(file, &project.limits).map_err(told)?;
    Ok(file)
}

/// The file the argument `name` names, whole, if it is what `target` says.
fn read_file(
    request: &ToolRequest<'_>,
    project: &Project,
    name: &str,
    target: Target,
) -> Result<ToolOutcome, ToolError> {
    let file = file_of(request, project, name, target)?;
    let bytes = request.project.read(file)?;
    // Only a file that is what it says it is, is handed out.
    target.check_form(&bytes).map_err(told)?;
    let mut members = Map::new();
    members.insert("file".to_owned(), json!(file));
    members.insert("sha256".to_owned(), json!(fingerprint(&bytes)));
    members.insert(name.to_owned(), easylabs_ir::parse(&bytes)?);
    Ok(ToolOutcome::Report(members))
}

/// A run as a list shows it to an agent: figures, and what went wrong by its code.
fn run_line(run: &RunSummary) -> Value {
    json!({
        "name": run.run_id,
        "state": match run.state {
            RunState::Running => "running",
            RunState::Interrupted => "interrupted",
            RunState::Finished => "finished",
            RunState::Failed => "failed",
            RunState::Cancelled => "cancelled",
            RunState::Damaged => "damaged",
        },
        "created": run.created_utc,
        "steps_planned": run.steps,
        "steps_done": run.last_step,
        "last_loss": run.last_loss,
        "checkpoint_at_step": run.checkpoint_step,
        "failure": run.last_failure.as_ref().map(|failure| failure.code.as_str()),
        "damage": run.problem.as_ref().map(|problem| problem.code.as_str()),
    })
}

impl AgentTool<'_> {
    /// `error` about the project folder itself as an agent is told it: where on this computer
    /// the project lies is not said.
    fn told_here(&self, error: CoreError) -> ToolError {
        let folders = KnownFolders::default()
            .with(&self.folder, ".")
            .with_written(&self.core.given(&self.folder), ".");
        told(error.bounded(MAX_SHOWN_BYTES, &folders))
    }

    fn describe_project(&self, project: &Project) -> Result<ToolOutcome, ToolError> {
        let own: Vec<String> = own_blocks(project)?.into_iter().map(|(id, _)| id).collect();
        report(json!({
            "name": project.file.name,
            "profile": project.effective.profile(),
            "graphs": project.graphs,
            "recipes": project.recipes,
            "datasets": project.datasets,
            "blocks": own,
        }))
    }

    fn list_runs(&self, project: &Project) -> Result<ToolOutcome, ToolError> {
        let runs = self.core.runs(project).map_err(told)?;
        let first = runs.len().saturating_sub(MOST_RUNS);
        let shown: Vec<Value> = runs[first..].iter().map(run_line).collect();
        report(json!({"runs": shown, "more": first > 0}))
    }

    fn read_run(&self, project: &Project, run: &str) -> Result<ToolOutcome, ToolError> {
        let detail = self.core.run_detail(project, run).map_err(told_of_run)?;
        let recipe = serde_json::to_value(&detail.recipe)
            .map_err(|_| refused("the recipe of the run could not be read"))?;
        report(json!({
            "run": run_line(&detail.summary),
            "device": detail.manifest.device,
            "engine": format!(
                "{} {}", detail.manifest.engine.name, detail.manifest.engine.version
            ),
            "seed": detail.recipe.seed,
            "recipe": recipe,
            "losses": compared::losses(self.core, project, run),
        }))
    }

    fn list_blocks(&self, project: &Project) -> Result<ToolOutcome, ToolError> {
        let built_in: Vec<Value> = library()?
            .block_texts(Language::En)
            .iter()
            .map(|block| {
                json!({
                    "id": block.id,
                    "kind": block.kind,
                    "title": block.title,
                    "summary": block.beginner,
                })
            })
            .collect();
        let own: Vec<Value> = own_blocks(project)?
            .into_iter()
            .map(|(id, file)| json!({"id": id, "file": file}))
            .collect();
        report(json!({"built_in": built_in, "own": own}))
    }

    fn read_block(&self, project: &Project, block: &str) -> Result<ToolOutcome, ToolError> {
        if let Some(text) = library()?.block_text(block, Language::En) {
            let explanation = serde_json::to_value(text)
                .map_err(|_| refused("the explanation of the block could not be read"))?;
            return report(json!({"block": block, "explanation": explanation}));
        }
        let own = self
            .core
            .block_text(project, &BlockId::new(block))
            .map_err(told)?
            .ok_or_else(|| ToolError::NotFound {
                what: format!(
                    "the block \"{}\"",
                    printable(&crate::clean_text(block, false, 128))
                ),
            })?;
        report(json!({"block": block, "file": own.file, "source": own.text}))
    }

    fn read_run_log(
        &self,
        project: &Project,
        run: &str,
        last: usize,
    ) -> Result<ToolOutcome, ToolError> {
        let mut events: VecDeque<Event> = VecDeque::new();
        let log = self
            .core
            .run_events(project, run, &mut |event| {
                events.push_back(event.clone());
                if events.len() > last {
                    events.pop_front();
                }
            })
            .map_err(told)?;
        let events = serde_json::to_value(&events)
            .map_err(|_| refused("the events of the run could not be read"))?;
        report(json!({"run": run, "events": events, "recorded": log.lines}))
    }

    fn read_samples(
        &self,
        project: &Project,
        dataset: &str,
        split: &str,
        entries: usize,
    ) -> Result<ToolOutcome, ToolError> {
        let sample = self
            .core
            .preview_dataset(project, dataset, split, entries)
            .map_err(|error| told(error.into()))?;
        report(json!({
            "dataset": dataset,
            "split": split,
            "entries": sample.items,
            "total": sample.total,
        }))
    }

    /// The proposal to let the file of the argument `name` hold the argument `content`.
    fn propose(
        &self,
        request: &ToolRequest<'_>,
        project: &Project,
        name: &str,
        target: Target,
    ) -> Result<ToolOutcome, ToolError> {
        let (_, limits) = self.core.writable(project).map_err(told)?;
        let file = file_of(request, project, name, target)?;
        let expected = request.arguments.text("expected_sha256");
        let current = match request.project.read(file) {
            Ok(bytes) => Some(bytes),
            Err(AccessError::NotFound { .. }) => None,
            Err(error) => return Err(error.into()),
        };
        if current.is_some() && expected.is_none() {
            return Err(refused(format!(
                "the file \"{file}\" exists; read it first and pass its sha256 as \
                 expected_sha256, so that the proposal says which state it is about"
            )));
        }
        let content = request.arguments.text("content").unwrap_or_default();
        let change = Change::new(target, file, content.as_bytes(), &limits).map_err(told)?;
        let same = current
            .and_then(|bytes| target.written(file, &bytes, &limits).ok())
            .is_some_and(|written| written == change.bytes);
        if same {
            return Err(refused(format!(
                "the file \"{file}\" says exactly this already; there is nothing to propose"
            )));
        }
        let summary = request.arguments.text("summary").unwrap_or_default();
        Ok(ToolOutcome::Proposal(ProposalDraft {
            summary: summary.to_owned(),
            targets: vec![ProposalTarget {
                path: file.to_owned(),
                expected_sha256: expected.map(str::to_owned),
            }],
            change: change.data().map_err(told)?,
        }))
    }
}

/// The texts about the blocks that come with EasyLabs.
fn library() -> Result<&'static Library, ToolError> {
    Library::builtin().map_err(|error| told(error.into()))
}

/// The blocks `project` describes itself, each by its id and the file that describes it.
/// Only the names of the files are looked at.
fn own_blocks(project: &Project) -> Result<Vec<(String, String)>, ToolError> {
    let described = list(
        &project.folder,
        BLOCKS_FOLDER,
        MANIFEST_SUFFIX,
        &project.limits,
    )
    .map_err(told)?;
    let id_of = |file: &str| {
        let name = file.strip_prefix(BLOCKS_FOLDER)?.strip_prefix('/')?;
        let suffix = if is_description(name) {
            MANIFEST_SUFFIX
        } else {
            BLOCK_SUFFIX
        };
        name.strip_suffix(suffix).map(str::to_owned)
    };
    let mut blocks: Vec<(String, String)> = project
        .blocks
        .iter()
        .chain(&described)
        .filter_map(|file| Some((id_of(file)?, file.clone())))
        .collect();
    blocks.sort();
    Ok(blocks)
}

#[cfg(test)]
mod tests {
    use super::*;
    use easylabs_api::CommandRegistry;

    #[test]
    fn no_tool_executes_and_every_description_passes_the_rules_of_the_registry() {
        let mut registry = CommandRegistry::new();
        for tool in Tool::ALL {
            let spec = tool.spec();
            assert_ne!(spec.level, CommandLevel::Execute, "{}", spec.id);
            registry.register(spec, ()).unwrap();
        }
    }

    #[test]
    fn only_the_tools_for_logs_and_samples_hand_out_more_than_figures() {
        let more: Vec<String> = Tool::ALL
            .into_iter()
            .filter(|tool| tool.release().is_some())
            .map(|tool| tool.spec().id)
            .collect();
        assert_eq!(more, ["read_run_log", "read_samples"]);
    }
}
