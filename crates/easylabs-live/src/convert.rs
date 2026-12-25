//! From the data of the core to the data of the window.

use crate::{shown::Shown, texts::built_in_block};
use easylabs_api::{
    BlockKind, BlockSpec, GradientCheck, InputSource, InputSpec, OutputSpec, ParamKind, ParamSpec,
    PlanError, Source, SourceFault, ValueCheck,
};
use easylabs_core::protocol::{
    BlockSummary, BlockVerdict, CheckSummary, GradientVerdict, GraphProblem, ValueVerdict,
};
use easylabs_core::{
    ChangedInput as CoreChanged, CoreError, DatasetFailure, DatasetState, Failure,
    JobEnd as CoreEnd, LineChange, OriginCheck, OriginDoubt, Project, RunState as CoreState,
    RunSummary as CoreSummary, SourceDiff, SplitState, VariantChanges,
};
use easylabs_data::{AnyManifest, DataError};
use easylabs_ir::{BlockId, Event, Hardware, PortRef, SafetyProfile};
use easylabs_workbench::{
    Acceptance, BlockInfo, ChangedInput, ComparedWith, CoreFailure, DatasetInfo, GraphCheck,
    JobEnd, ProjectInfo, RunId, RunState, RunSummary, SourceChange, SourceLine, SourcePlace,
    SplitIntegrity, VariantDifference,
};
use std::path::{Path, PathBuf};

/// The failure of the window for `error` of the core, its message as `shown` shows it: no
/// folder of the machine, paths of the project relative to it, no hidden characters.
pub(crate) fn failure(error: &CoreError, shown: &Shown) -> CoreFailure {
    let mut failure = match error {
        CoreError::Format(error) => CoreFailure::from(error.clone()),
        CoreError::Graph(error) => CoreFailure::from(error.clone()),
        CoreError::Log(error) => CoreFailure::from(error.clone()),
        CoreError::Worker(failure) => {
            CoreFailure::worker(&failure.code, &failure.message, failure.node.clone())
                .with_cause(failure.cause.clone())
        }
        CoreError::SettingsOfAnotherAccount { command } => {
            CoreFailure::other(error.code(), error.to_string()).of_another_account(command)
        }
        // A shortened error keeps its node and whether a check reports it.
        CoreError::Shortened {
            code,
            message,
            node,
            graph_problem,
            ..
        } if *graph_problem || node.is_some() => CoreFailure::worker(code, message, node.clone()),
        other => match other.node() {
            Some(node) => CoreFailure::worker(other.code(), other.to_string(), Some(node.clone())),
            None => CoreFailure::other(other.code(), other.to_string()),
        },
    };
    failure.message = shown.text(&failure.message);
    failure
}

/// The failure of the window for a failure the core reports for a job or a run.
pub(crate) fn reported(failure: &Failure, shown: &Shown) -> CoreFailure {
    CoreFailure::worker(
        &failure.code,
        shown.text(&failure.message),
        failure.node.clone(),
    )
    .with_cause(failure.cause.clone())
}

/// What a check found out about a graph, for the window.
pub(crate) fn graph_check(summary: CheckSummary, shown: &Shown) -> GraphCheck {
    let problems: Vec<CoreFailure> = summary
        .problems
        .iter()
        .map(|problem| graph_problem(problem, shown))
        .collect();
    let mut check = GraphCheck {
        parameter_count: problems.is_empty().then_some(summary.parameter_count),
        problems,
        ..GraphCheck::default()
    };
    for known in summary.nodes {
        for (port, kind) in known.outputs {
            let node = known.node.clone();
            check.port_types.insert(PortRef { node, port }, kind);
        }
        check
            .node_parameters
            .insert(known.node, known.parameter_count);
    }
    check
}

/// A problem of a graph for the window: the error the worker found, made again from what it
/// states, so that the window knows its place and words it itself. One that cannot be made
/// again is shown as the worker words it.
fn graph_problem(problem: &GraphProblem, shown: &Shown) -> CoreFailure {
    let told = &problem.failure;
    let values = problem.values.iter();
    let values = values.map(|(name, value)| (name.clone(), shown.text(value)));
    let error = PlanError::from_values(&told.code, told.node.as_ref(), &values.collect());
    let Some(error) = error else {
        return reported(told, shown);
    };
    CoreFailure {
        message: shown.text(&told.message),
        ..CoreFailure::from(error)
    }
}

/// The failure of the window for a failure with the datasets of a project.
pub(crate) fn dataset_failure(error: &DatasetFailure, shown: &Shown) -> CoreFailure {
    match error {
        DatasetFailure::Core(error) => failure(error, shown),
        DatasetFailure::Data(error) => other_failure(error, shown),
    }
}

/// The failure of the window for an error of a dataset itself.
pub(crate) fn other_failure(error: &DataError, shown: &Shown) -> CoreFailure {
    CoreFailure::other(error.code(), shown.text(&error.to_string()))
}

/// A path as people write it: without the prefix Windows puts before resolved paths
/// (`\\?\`, for shares `\\?\UNC\`).
fn shown(path: &Path) -> String {
    let text = path.display().to_string();
    match text.strip_prefix(r"\\?\UNC\") {
        Some(share) => format!(r"\\{share}"),
        None => text.strip_prefix(r"\\?\").unwrap_or(&text).to_owned(),
    }
}

/// The folder of a project the way the window keeps it: without the prefix of resolved
/// paths, which the core accepts as well.
pub(crate) fn plain_folder(path: &Path) -> PathBuf {
    PathBuf::from(shown(path))
}

/// The project as the window sees it. Its limits are those of the profile in effect, or,
/// for a folder open for reading only, those of the learning profile: a folder the user
/// has not allowed gets nothing freer than one allowed in the strictest profile.
pub(crate) fn project_info(project: &Project, hardware: &Hardware) -> ProjectInfo {
    let limits = project
        .effective
        .profile()
        .unwrap_or(SafetyProfile::Learning)
        .limits(hardware);
    ProjectInfo {
        folder: plain_folder(&project.folder),
        file: project.file.clone(),
        profile: project.effective,
        limits,
        graphs: project.graphs.clone(),
        recipes: project.recipes.clone(),
    }
}

/// The state of a run, one for one.
pub(crate) fn run_state(state: CoreState) -> RunState {
    match state {
        CoreState::Running => RunState::Running,
        CoreState::Interrupted => RunState::Interrupted,
        CoreState::Finished => RunState::Finished,
        CoreState::Failed => RunState::Failed,
        CoreState::Cancelled => RunState::Cancelled,
        CoreState::Damaged => RunState::Damaged,
    }
}

/// What changed since a run, one for one.
pub(crate) fn changed_input(changed: CoreChanged) -> ChangedInput {
    match changed {
        CoreChanged::Graph => ChangedInput::Graph,
        CoreChanged::Data => ChangedInput::Data,
        CoreChanged::Block => ChangedInput::Block,
        CoreChanged::Start => ChangedInput::Start,
    }
}

/// One line of the run table. `graph` and `seed` are those of the run's recipe, if it could
/// be read.
pub(crate) fn run_summary(
    summary: &CoreSummary,
    graph: Option<String>,
    seed: Option<u64>,
    shown: &Shown,
) -> RunSummary {
    RunSummary {
        run: RunId::new(&summary.run_id),
        state: run_state(summary.state),
        created_utc: summary.created_utc.clone(),
        graph,
        seed,
        last_step: summary.last_step,
        last_loss: summary.last_loss,
        has_checkpoint: summary.checkpoint_step.is_some(),
        problem: summary
            .problem
            .as_ref()
            .map(|problem| reported(problem, shown)),
        resumable: summary.resumable,
        place: summary.remote.as_ref().map(crate::machines::place),
    }
}

/// An event of a run as the window shows it: the message of a failure as `shown` shows it,
/// every other event as it is.
pub(crate) fn shown_event(event: &Event, shown: &Shown) -> Event {
    match event {
        Event::Failed {
            step,
            code,
            message,
        } => Event::Failed {
            step: *step,
            code: code.clone(),
            message: shown.text(message),
        },
        other => other.clone(),
    }
}

/// How a job ended.
pub(crate) fn end_of(end: CoreEnd, shown: &Shown) -> JobEnd {
    match end {
        CoreEnd::Finished => JobEnd::Finished,
        CoreEnd::Cancelled => JobEnd::Cancelled,
        CoreEnd::Failed(failure) => JobEnd::Failed(reported(&failure, shown)),
    }
}

/// Why nothing is said of the gradient of a block of the engine.
const GRADIENT_NOT_REPORTED: &str =
    "a block of the engine is tested with the engine, not when its project is opened";

/// A block of the project as the window sees it.
///
/// A built-in block, which has no file, comes with its texts in both languages from
/// `easylabs-std`; a block of the project has only those of its file.
/// `source` is the formula or script of a block of the project, read from its file, and
/// `origin` the block a variant was made from. `shown` cleans the message of a refusal.
pub(crate) fn block_info(
    summary: &BlockSummary,
    source: Option<String>,
    origin: Option<BlockId>,
    shown: &Shown,
) -> BlockInfo {
    let source = match summary.source.as_str() {
        "native" => Source::Native,
        "script" => Source::Script(source.unwrap_or_default()),
        _ => Source::Formula(source.unwrap_or_default()),
    };
    let params = summary
        .params
        .iter()
        .map(|param| ParamSpec {
            name: param.name.clone(),
            kind: match param.kind.as_str() {
                "int" => ParamKind::Int,
                "float" => ParamKind::Float,
                "bool" => ParamKind::Bool,
                _ => ParamKind::Text,
            },
            default: param.default.clone(),
            summary: param.summary.clone(),
            advanced: false,
        })
        .collect();
    let inputs = summary
        .inputs
        .iter()
        .map(|input| InputSpec {
            name: input.name.clone(),
            summary: input.summary.clone(),
            source: if input.from_batch {
                InputSource::Batch
            } else {
                InputSource::Node
            },
        })
        .collect();
    let outputs = summary
        .outputs
        .iter()
        .map(|output| OutputSpec::new(&output.name, &output.summary))
        .collect();
    BlockInfo {
        spec: BlockSpec {
            id: summary.id.clone(),
            kind: block_kind(&summary.kind),
            title: summary.title.clone(),
            summary: summary.summary.clone(),
            params,
            inputs,
            outputs,
            source,
            origin,
        },
        texts: match summary.file {
            None => built_in_block(summary.id.as_str()),
            Some(_) => None,
        },
        acceptance: acceptance(summary, shown),
        file: summary.file.as_ref().map(PathBuf::from),
        refuses_tokens: summary.refuses_tokens,
    }
}

/// Whether the block of `summary` can be used, and if not, why.
fn acceptance(summary: &BlockSummary, shown: &Shown) -> Acceptance {
    let failed = |place| {
        // A block that cannot be used always comes with its reason.
        let problem = summary.problem.as_ref();
        Acceptance::Failed {
            code: problem
                .map(|problem| problem.code.clone())
                .unwrap_or_default(),
            message: problem.map_or_else(String::new, |problem| shown.text(&problem.message)),
            place,
            fault: summary.fault.as_ref().map(|fault| SourceFault {
                code: fault.code.clone(),
                values: fault
                    .values
                    .iter()
                    .map(|(name, value)| (name.clone(), shown.text(value)))
                    .collect(),
            }),
        }
    };
    match &summary.verdict {
        BlockVerdict::NotAllowed => Acceptance::NotChecked,
        BlockVerdict::GradientUnchecked => Acceptance::GradientUnchecked,
        BlockVerdict::Rejected { file, line, column } => {
            failed(file.as_ref().map(|file| SourcePlace {
                file: shown.text(file),
                line: *line,
                column: *column,
            }))
        }
        BlockVerdict::BuiltIn | BlockVerdict::Accepted { .. } if summary.problem.is_some() => {
            failed(None)
        }
        BlockVerdict::BuiltIn => Acceptance::Passed {
            gradient: GradientCheck::NotRun {
                reason: GRADIENT_NOT_REPORTED.to_owned(),
            },
            values: None,
        },
        BlockVerdict::Accepted { gradient, values } => Acceptance::Passed {
            gradient: match gradient {
                GradientVerdict::Passed { points } => GradientCheck::Passed {
                    points: usize::try_from(*points).unwrap_or(usize::MAX),
                },
                GradientVerdict::NotApplicable => GradientCheck::NotApplicable,
            },
            values: Some(match values {
                ValueVerdict::Reference => ValueCheck::Reference,
                ValueVerdict::Recomputed => ValueCheck::Recomputed,
                ValueVerdict::ConsistentOnly => ValueCheck::ConsistentOnly,
            }),
        },
    }
}

/// How a variant differs from its original, as the window sees it.
pub(crate) fn difference(changes: VariantChanges) -> VariantDifference {
    VariantDifference {
        origin: changes.origin,
        with: match changes.check {
            _ if changes.against_changed_origin => ComparedWith::ChangedOriginal,
            OriginCheck::Confirmed { .. } => ComparedWith::Original,
            OriginCheck::NotConfirmed {
                reason: OriginDoubt::Unknown,
            } => ComparedWith::KeptCopyAlone,
            OriginCheck::NotConfirmed { .. } => ComparedWith::KeptCopy,
        },
        same: changes.diff.is_unchanged(),
        lines: source_lines(changes.diff),
    }
}

/// The lines of a difference as the window sees them.
pub(crate) fn source_lines(diff: SourceDiff) -> Vec<SourceLine> {
    diff.lines
        .into_iter()
        .map(|line| SourceLine {
            change: match line.change {
                LineChange::Same => SourceChange::Same,
                LineChange::Removed => SourceChange::Removed,
                LineChange::Added => SourceChange::Added,
            },
            before: line.old_line,
            after: line.new_line,
            text: line.text,
        })
        .collect()
}

/// The kind of a block by the name the worker gives it. A block whose file cannot be read
/// has no kind; it counts as a layer and is shown with its failed check.
fn block_kind(name: &str) -> BlockKind {
    match name {
        "loss" => BlockKind::Loss,
        "optimizer" => BlockKind::Optimizer,
        "schedule" => BlockKind::Schedule,
        "sampler" => BlockKind::Sampler,
        "metric" => BlockKind::Metric,
        "data step" => BlockKind::DataStep,
        _ => BlockKind::Layer,
    }
}

/// A dataset as the window sees it, or `None` if its description cannot be read or is that
/// of a dataset of media: the window needs a description of splits for every dataset it
/// lists, and no recipe can use pictures, sounds or videos yet. Those are listed by
/// [`Core::media_datasets`](easylabs_workbench::Core::media_datasets).
pub(crate) fn dataset_info(state: &DatasetState) -> Option<DatasetInfo> {
    let manifest = match state.manifest.as_ref().ok()? {
        AnyManifest::Text(manifest) => manifest.clone(),
        AnyManifest::Media(_) => return None,
    };
    let splits = state
        .splits
        .iter()
        .map(|(name, split)| (name.clone(), split_integrity(split)))
        .collect();
    Some(DatasetInfo {
        file: state.file.clone(),
        manifest,
        splits,
    })
}

fn split_integrity(state: &SplitState) -> SplitIntegrity {
    match state {
        SplitState::Verified => SplitIntegrity::Verified,
        SplitState::Changed { expected, found } => SplitIntegrity::Changed {
            expected: expected.clone(),
            found: found.clone(),
        },
        SplitState::Missing => SplitIntegrity::Missing,
        SplitState::NotChecked => SplitIntegrity::NotChecked,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use easylabs_core::protocol::NodeSummary;
    use easylabs_ir::{DType, Dim, NodeId, TensorType};
    use easylabs_workbench::FailureDetail;
    use std::collections::BTreeMap;

    /// The type of some features.
    fn kind() -> TensorType {
        TensorType {
            dtype: DType::F32,
            shape: vec![Dim::Symbol("batch".to_owned()), Dim::Fixed(4)],
        }
    }

    #[test]
    fn a_message_names_paths_inside_the_project_only() {
        let folder = Path::new(r"\\?\C:\work\lab");
        let message = r#"reading "\\?\C:\work\lab\graphs\main.json" failed; see C:\work\lab"#;
        assert_eq!(
            crate::shown::name_folder(message, folder, "."),
            r#"reading "graphs\main.json" failed; see ."#
        );
        let folder = Path::new("/home/someone/lab");
        assert_eq!(
            crate::shown::name_folder(
                "opening \"/home/someone/lab/data/x.json\" failed",
                folder,
                ".",
            ),
            "opening \"data/x.json\" failed"
        );
    }

    #[test]
    fn every_state_of_the_core_has_its_own_state_in_the_window() {
        let states = [
            CoreState::Running,
            CoreState::Interrupted,
            CoreState::Finished,
            CoreState::Failed,
            CoreState::Cancelled,
            CoreState::Damaged,
        ];
        let mapped: Vec<RunState> = states.into_iter().map(run_state).collect();
        assert_eq!(mapped, RunState::ALL);
    }

    /// The window explains what lies behind a failure, so the code of that has to reach it.
    #[test]
    fn what_lies_behind_a_failure_reaches_the_window() {
        let shown = Shown::default();
        let goes_on = Failure {
            cause: Some("EL-REMOTE-121".to_owned()),
            ..Failure::new("EL-CORE-181", "there is no connection to the run")
        };
        for told in [
            reported(&goes_on, &shown),
            failure(&CoreError::Worker(goes_on.clone()), &shown),
        ] {
            assert_eq!(told.code, "EL-CORE-181");
            assert_eq!(told.cause.as_deref(), Some("EL-REMOTE-121"));
        }
        let plain = Failure::new("EL-API-232", "the node cannot be built");
        assert_eq!(reported(&plain, &shown).cause, None);
    }

    /// The window knows the place of a problem and words it itself only if the error of the
    /// worker arrives whole.
    #[test]
    fn a_problem_of_a_graph_is_the_error_the_worker_found() {
        let shown = Shown::default().with(Path::new("/home/someone/lab"), ".");
        let error = PlanError::MissingInput {
            node: "act".into(),
            block: "std.gelu".to_owned(),
            input: "x".to_owned(),
        };
        let told = |code: &str, values| GraphProblem {
            failure: Failure {
                node: Some("act".into()),
                ..Failure::new(code, "see /home/someone/lab/graphs/main.json")
            },
            values,
        };
        let summary = CheckSummary {
            parameter_count: 12,
            frozen_parameter_count: None,
            adapter_matrices: Vec::new(),
            pairs: None,
            outputs: Vec::new(),
            sequence_length: None,
            data_bytes: None,
            device: None,
            nodes: vec![NodeSummary {
                node: "emb".into(),
                outputs: BTreeMap::from([("out".to_owned(), kind())]),
                parameter_count: 12,
            }],
            problems: Vec::new(),
        };
        let sound = graph_check(summary.clone(), &shown);
        assert_eq!(sound.parameter_count, Some(12));
        assert_eq!(
            sound.node_parameters,
            BTreeMap::from([(NodeId::new("emb"), 12)])
        );
        let out = PortRef {
            node: "emb".into(),
            port: "out".to_owned(),
        };
        assert_eq!(sound.port_types, BTreeMap::from([(out, kind())]));

        let broken = CheckSummary {
            problems: vec![
                told(error.code(), error.values()),
                // A kind nobody here knows, and one that does not state what it has to.
                told("EL-WORKER-002", BTreeMap::new()),
                told(error.code(), BTreeMap::new()),
            ],
            ..summary
        };
        let broken = graph_check(broken, &shown);
        assert_eq!(broken.port_types, sound.port_types);
        assert_eq!(broken.parameter_count, None);
        let details: Vec<&FailureDetail> = broken
            .problems
            .iter()
            .map(|problem| &*problem.detail)
            .collect();
        let of_the_worker = FailureDetail::Worker {
            node: Some("act".into()),
        };
        assert_eq!(
            details,
            [&FailureDetail::Plan(error), &of_the_worker, &of_the_worker]
        );
        for problem in &broken.problems {
            assert_eq!(problem.message, "see graphs/main.json");
        }
    }

    /// The window shows the command itself, not only that there is one.
    #[test]
    fn the_command_that_gives_the_settings_back_reaches_the_window() {
        let command = "sudo chown -R \"$USER\" \"$HOME/.local/share/EasyLabs\"";
        let error = CoreError::SettingsOfAnotherAccount {
            command: command.to_owned(),
        };
        let shown = failure(&error, &Shown::default());
        assert_eq!(shown.code, "EL-CORE-033");
        assert!(shown.message.ends_with(command), "{shown}");
        assert_eq!(shown.values(), [("command".to_owned(), command.to_owned())]);
    }

    /// A problem of a graph whose message the core shortened stays a problem of the graph,
    /// at its node, in the window.
    #[test]
    fn a_shortened_problem_of_a_graph_keeps_its_node_in_the_window() {
        let node = NodeId::new("dense");
        let error = CoreError::Shortened {
            code: "EL-API-232".to_owned(),
            message: "the node cannot be built".to_owned(),
            node: Some(node.clone()),
            graph_problem: true,
            left_over: Vec::new(),
        };
        assert!(error.is_graph_problem());
        let shown = failure(&error, &Shown::default());
        assert_eq!(shown.code, "EL-API-232");
        assert_eq!(*shown.detail, FailureDetail::Worker { node: Some(node) });
        let other = CoreError::Shortened {
            code: "EL-CORE-001".to_owned(),
            message: "reading failed".to_owned(),
            node: None,
            graph_problem: false,
            left_over: Vec::new(),
        };
        assert!(!other.is_graph_problem());
        assert_eq!(
            *failure(&other, &Shown::default()).detail,
            FailureDetail::Other
        );
        let node = NodeId::new("dense");
        let block = CoreError::BlockFile {
            file: "blocks/double.toml".to_owned(),
            reason: "the title is empty".to_owned(),
            node: Some(node.clone()),
        };
        let shown = failure(&block, &Shown::default());
        assert_eq!(shown.code, "EL-CORE-021");
        assert_eq!(*shown.detail, FailureDetail::Worker { node: Some(node) });
    }
}
