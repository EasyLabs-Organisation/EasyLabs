//! The short orders: the devices, the blocks, a check.

use crate::{
    Outcome,
    blocks::{block_summary, engine_registry, project_blocks, run_registry},
    channel::Output,
    data::load_training,
    failure::{coded, engine_call, from_engine, guarded, within},
    graph_input::{IDS, token_input, training_batch},
    lora,
    preference::{
        Halt, preference_batch,
        run::{PairRun, prefer},
    },
    start,
    train::checkpoint_limit,
};
use easylabs_api::{
    CompileRequest, Engine, PlanError, PlannedNode, PortTypes, Registry, Source, plan_graph,
    survey_graph,
};
use easylabs_core::{
    Failure, clean_text, name_folder,
    protocol::{
        BlockRef, BlockSummary, CheckRequest, CheckSummary, DeviceSummary, GraphProblem,
        NodeSummary, WorkerMessage,
    },
};
use easylabs_data::TRAIN_SPLIT;
use easylabs_engine::BurnEngine;
use easylabs_ir::{DType, Dim, Limits, Node, TensorType, check_identifier};
use std::{io::Write, ops::ControlFlow, path::Path};

/// Sends `answer`, or reports `failure`.
fn reply<W: Write>(output: &mut Output<W>, answer: Result<WorkerMessage, Failure>) -> Outcome {
    match answer {
        Ok(message) if output.send(&message) => Outcome::Done,
        Ok(_) => Outcome::Broken,
        Err(failure) => output.fail(&failure),
    }
}

/// Answers the order for the devices.
pub(crate) fn devices<W: Write>(engine: &BurnEngine, output: &mut Output<W>) -> Outcome {
    let answer = guarded("listing the devices", || {
        Ok(WorkerMessage::Devices {
            devices: engine
                .devices()
                .into_iter()
                .map(|device| DeviceSummary {
                    kind: device.kind,
                    name: device.name,
                    repeats_exactly: device.repeats_exactly,
                })
                .collect(),
        })
    });
    reply(output, answer)
}

/// Answers the order for the blocks: those of the engine, then each block of the project
/// with its state, compiled and checked only if the user `allowed` the project. Blocks of a
/// project come only with the folder of that project.
pub(crate) fn blocks<W: Write>(
    project: Option<&Path>,
    limits: &Limits,
    references: &[BlockRef],
    allowed: bool,
    output: &mut Output<W>,
) -> Outcome {
    let answer = guarded("listing the blocks", || {
        let mut blocks: Vec<BlockSummary> = engine_registry()?
            .blocks()
            .map(|block| block_summary(block, None))
            .collect();
        if let Some(project) = project {
            let engine = BurnEngine::new().with_checkpoint_limit(checkpoint_limit(limits));
            blocks.extend(project_blocks(
                project, references, limits, &engine, allowed,
            )?);
        } else if !references.is_empty() {
            return Err(crate::failure::failure(
                crate::codes::PROTOCOL,
                "the order names blocks of a project without the project folder",
            ));
        }
        Ok(WorkerMessage::Blocks { blocks })
    });
    let answer = answer.map_err(|failure| match project {
        Some(project) => within(failure, project),
        None => failure,
    });
    reply(output, answer)
}

/// Answers the order to check a graph or a whole run.
pub(crate) fn check<W: Write>(check: &CheckRequest, output: &mut Output<W>) -> Outcome {
    let answer = guarded("checking", || {
        checked(check).map(|report| WorkerMessage::Checked {
            report: report.in_one_line(),
        })
    });
    reply(
        output,
        answer.map_err(|failure| within(failure, &check.project)),
    )
}

fn checked(check: &CheckRequest) -> Result<CheckSummary, Failure> {
    let limits = &check.limits;
    let engine = BurnEngine::new().with_checkpoint_limit(checkpoint_limit(limits));
    let registry = run_registry(&check.project, &check.blocks, &check.graph, limits, &engine)?;
    let Some(recipe) = &check.recipe else {
        return graph_alone(check, &registry);
    };
    recipe
        .check(limits)
        .map_err(|error| coded(error.code(), &error))?;
    let input = token_input(&check.graph)?;
    let rows = usize::try_from(recipe.batch).unwrap_or(usize::MAX);
    let mut pairs = None;
    let (data_bytes, length) = match &check.dataset {
        Some(dataset) => {
            dataset
                .check(limits)
                .map_err(|error| coded(error.code(), &error))?;
            if recipe.preference.is_some() {
                let go_on = &mut || ControlFlow::Continue(());
                let run =
                    PairRun::load(&check.project, dataset, &check.graph, &input, limits, go_on)
                        .map_err(Halt::into_failure)?;
                pairs = Some(run);
            }
            if let Some(run) = &pairs {
                let learned = dataset
                    .splits
                    .iter()
                    .find(|split| split.name == TRAIN_SPLIT);
                (learned.map(|split| split.bytes), run.longest())
            } else {
                let data = load_training(&check.project, dataset, &input, limits)?;
                (Some(data.bytes()), data.length())
            }
        }
        None => (None, input.context),
    };
    let batch = if recipe.preference.is_some() {
        preference_batch()
    } else {
        training_batch(rows, length)
    };
    let plan = engine_call("checking the graph", || {
        plan_graph(&check.graph, &registry, limits, &batch).map_err(Into::into)
    })?;
    let request = CompileRequest {
        graph: &check.graph,
        registry: &registry,
        limits,
        batch: &batch,
        loss: &recipe.loss,
        optimizer: &recipe.optimizer,
        schedule: &recipe.schedule,
        total_steps: recipe.steps,
        device: recipe.device,
        seed: recipe.seed,
    };
    let mut session = engine_call("preparing the run", || engine.compile(&request))?;
    // The weights are loaded as a run loads them, so that the check and the run say the same.
    start::begin(
        session.as_mut(),
        &check.graph,
        &check.project,
        recipe,
        check.start.as_ref(),
        limits,
    )?;
    lora::attach(session.as_mut(), recipe)?;
    prefer(session.as_mut(), recipe)?;
    let counted = engine_call("counting the numbers that train", || {
        session.parameter_count()
    })?;
    drop(session);
    let adapter_matrices = recipe.adapter.as_ref().map_or_else(Vec::new, |adapter| {
        lora::matrices(&plan, &check.graph, adapter)
    });
    // A check on the processor does not look for a graphics card.
    let device = engine.device(recipe.device).map(|device| device.name);
    Ok(CheckSummary {
        parameter_count: counted.trainable,
        frozen_parameter_count: Some(counted.frozen),
        adapter_matrices,
        pairs: pairs.map(|run| u64::try_from(run.pairs()).unwrap_or(u64::MAX)),
        outputs: plan.output_types.iter().map(ToString::to_string).collect(),
        sequence_length: Some(u64::try_from(length).unwrap_or(u64::MAX)),
        data_bytes,
        device,
        nodes: node_summaries(&plan.nodes, limits),
        problems: Vec::new(),
    })
}

/// Looks at the graph of `check` alone, without data: what is known of every node, and
/// everything that is wrong with the graph.
///
/// The graph is fed with sequences of the length of its token input, if it has one. How many
/// there are at a time is left open: only a recipe says it.
fn graph_alone(check: &CheckRequest, registry: &Registry) -> Result<CheckSummary, Failure> {
    let survey = |sequences: Dim| {
        let batch = token_input(&check.graph).map_or_else(
            |_| PortTypes::new(),
            |input| {
                let ids = TensorType {
                    dtype: DType::I64,
                    shape: vec![sequences, Dim::Fixed(input.context)],
                };
                PortTypes::from([(IDS.to_owned(), ids)])
            },
        );
        guarded("checking the graph", || {
            Ok(survey_graph(&check.graph, registry, &check.limits, &batch))
        })
    };
    let mut found = survey(Dim::Symbol("batch".to_owned()))?;
    let misfits = |problem: &PlanError| matches!(problem, PlanError::Shape { .. });
    let is_script = |node: &Node| {
        let block = registry.get(&node.block);
        block.is_some_and(|block| matches!(block.spec.source, Source::Script(_)))
    };
    if found.problems.iter().any(misfits) && check.graph.nodes.iter().any(is_script) {
        // A script may compute with the number of sequences. What it says of a number that is
        // left open is no fault of the graph, and hides the faults that are there.
        found = survey(Dim::Fixed(1))?;
    }
    let outputs = found.output_types.iter().flatten();
    let problem = |error| graph_problem(error, &check.project);
    Ok(CheckSummary {
        parameter_count: found.parameter_count,
        frozen_parameter_count: None,
        adapter_matrices: Vec::new(),
        pairs: None,
        outputs: outputs.map(ToString::to_string).collect(),
        sequence_length: None,
        data_bytes: None,
        device: None,
        nodes: node_summaries(&found.nodes, &check.limits),
        problems: found.problems.into_iter().map(problem).collect(),
    })
}

/// What is known of `nodes`, as the core can read it. A type with a length whose name is no
/// identifier is left out; a script can make up such a name.
fn node_summaries(nodes: &[PlannedNode], limits: &Limits) -> Vec<NodeSummary> {
    let readable = |dim: &Dim| match dim {
        Dim::Fixed(_) => true,
        Dim::Symbol(name) => check_identifier(name, limits.graph.max_identifier_bytes).is_ok(),
    };
    nodes
        .iter()
        .map(|node| {
            let mut outputs = node.output_types.clone();
            outputs.retain(|_, kind| kind.shape.iter().all(readable));
            NodeSummary {
                node: node.id.clone(),
                outputs,
                parameter_count: node.parameter_count().unwrap_or(u64::MAX),
            }
        })
        .collect()
}

/// `error` with everything it states. In each text the folder `project` is named as
/// [`within`] names it, and no text is longer than the core passes on.
fn graph_problem(error: PlanError, project: &Path) -> GraphProblem {
    const MAX_TEXT_BYTES: usize = 8_192;
    let clean = |text: &str| clean_text(&name_folder(text, project, "."), true, MAX_TEXT_BYTES);
    let values = error.values();
    let failure = from_engine(&error.into());
    GraphProblem {
        failure: Failure {
            message: clean(&failure.message),
            ..failure
        },
        values: values
            .into_iter()
            .map(|(name, value)| (name, clean(&value)))
            .collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::{graph_problem, node_summaries};
    use crate::{blocks::engine_registry, graph_input::training_batch};
    use easylabs_api::{BlockError, PlanError, survey_graph};
    use easylabs_core::protocol::{WorkerMessage, decode_line, encode_line};
    use easylabs_ir::{Dim, Graph, Hardware, NodeId, SafetyProfile};
    use std::path::Path;

    #[test]
    fn a_length_with_a_name_the_core_cannot_read_leaves_the_rest_readable() {
        let text = r#"{"schema_version":1,"name":"g","nodes":[
            {"id":"ids","block":"std.input_ids","params":{"vocab":16,"context":4}},
            {"id":"emb","block":"std.embedding","params":{"vocab":16,"width":8},
             "inputs":{"x":{"node":"ids","port":"out"}}}
        ],"outputs":[{"node":"emb","port":"out"}]}"#;
        let graph = Graph::from_json(text.as_bytes()).unwrap();
        let limits = SafetyProfile::Learning.limits(&Hardware { memory_mib: 8_192 });
        let registry = engine_registry().unwrap();
        let mut found = survey_graph(&graph, &registry, &limits, &training_batch(2, 4));
        assert!(found.problems.is_empty(), "{:?}", found.problems);
        for (name, readable) in [("batch", true), ("two words", false), ("", false)] {
            let made_up = found.nodes[0].output_types.get_mut("out").unwrap();
            made_up.shape[0] = Dim::Symbol(name.to_owned());
            let known = node_summaries(&found.nodes, &limits);
            assert_eq!(known[0].outputs.contains_key("out"), readable, "{name:?}");
            assert!(known[1].outputs.contains_key("out"), "{name:?}");
            assert_eq!(known[1].parameter_count, 16 * 8);
        }
    }

    #[test]
    fn a_problem_crosses_with_what_it_states_and_without_the_folder_of_the_project() {
        let project = Path::new("/home/someone/lab");
        let error = PlanError::Shape {
            node: NodeId::new("act"),
            source: BlockError::Input {
                input: "x".to_owned(),
                reason: format!(
                    "see /home/someone/lab/blocks/my.act.rhai\u{7}{}",
                    "y".repeat(100_000)
                ),
            },
        };
        let problem = graph_problem(error, project);
        assert_eq!(problem.failure.code, "EL-API-237");
        assert_eq!(problem.failure.node, Some(NodeId::new("act")));
        assert_eq!(problem.values["input"], "x");
        for text in [&problem.failure.message, &problem.values["reason"]] {
            assert!(text.contains("see blocks/my.act.rhai?y"), "{text}");
            assert!(text.len() <= 8_192, "{}", text.len());
        }
        let node = problem.failure.node.clone();
        let again = PlanError::from_values(&problem.failure.code, node.as_ref(), &problem.values);
        assert_eq!(again.unwrap().code(), "EL-API-237");
        let line = encode_line(&WorkerMessage::Failure {
            failure: problem.failure,
        });
        let read = decode_line::<WorkerMessage>(line.unwrap().trim_end().as_bytes());
        assert!(read.is_ok(), "{read:?}");
    }
}
