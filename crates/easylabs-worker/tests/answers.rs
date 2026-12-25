//! The short orders of the real worker through the core: devices, blocks and checks, and a
//! formula block of the project inside a run.

mod common;

use common::{Lab, finish};
use easylabs_core::{
    CoreError, JobEnd,
    protocol::{CheckSummary, NodeSummary},
};
use easylabs_ir::{DeviceChoice, Graph, JsonFile, RunManifest};
use std::fs;

/// A layer written as a formula: a leaky rectifier.
const LEAKY: &str = r#"schema_version = 1
id = "my.leaky"
kind = "layer"
title = "Leaky rectifier"
summary = "Lets a small part of negative values through."
source = """
param slope = 0.2  # How much of a negative value passes.
relu(x) - slope * relu(-x)
"""
"#;

/// A block file whose formula is not valid.
const BROKEN: &str = r#"schema_version = 1
id = "my.broken"
kind = "layer"
title = "Broken"
summary = "A formula with a syntax error."
source = "relu(x"
"#;

#[test]
fn the_devices_include_the_processor() {
    let lab = Lab::new("devices");
    let devices = lab.core.devices().unwrap();
    let cpu = devices
        .iter()
        .find(|device| device.kind == DeviceChoice::Cpu)
        .unwrap();
    assert_eq!(cpu.name, "CPU (Burn Flex)");
    assert!(cpu.repeats_exactly);
}

#[test]
fn the_blocks_of_the_engine_and_of_the_project_are_listed_with_their_check() {
    let lab = Lab::new("blocks");
    lab.write("blocks/my.leaky.toml", LEAKY.as_bytes());
    lab.write("blocks/my.broken.toml", BROKEN.as_bytes());
    let project = lab.core.open_project(&lab.project.folder).unwrap();
    let blocks = lab.core.blocks(Some(&project)).unwrap();
    let find = |id: &str| blocks.iter().find(|block| block.id.as_str() == id).unwrap();
    let linear = find("std.linear");
    assert_eq!(linear.source, "native");
    assert!(linear.problem.is_none());
    let leaky = find("my.leaky");
    assert_eq!(leaky.source, "formula");
    assert_eq!(leaky.kind, "layer");
    assert_eq!(leaky.file.as_deref(), Some("blocks/my.leaky.toml"));
    assert!(leaky.problem.is_none(), "{:?}", leaky.problem);
    assert_eq!(leaky.params[0].name, "slope");
    let broken = find("my.broken");
    let problem = broken.problem.as_ref().unwrap();
    assert_eq!(problem.code, "EL-FORMULA-024", "{problem}");
    assert_eq!(broken.fault.as_ref().unwrap().code, "EL-FORMULA-024");
    let engine_only = lab.core.blocks(None).unwrap();
    assert!(engine_only.iter().all(|block| block.source == "native"));
}

#[test]
fn a_check_of_the_template_reports_its_model_and_data() {
    let lab = Lab::new("check");
    let recipe = lab.recipe("recipes/default.json");
    let report = lab.core.check(&lab.project, &recipe).unwrap();
    assert!(report.parameter_count > 10_000, "{report:?}");
    assert_eq!(report.outputs, ["f32[8, 16, 256]"]);
    assert_eq!(report.sequence_length, Some(16));
    let text = fs::read(lab.project.folder.join("data/tiny/train.txt")).unwrap();
    assert_eq!(report.data_bytes, Some(text.len() as u64));
    assert_eq!(report.device.as_deref(), Some("CPU (Burn Flex)"));
}

#[test]
fn a_check_names_the_node_of_a_broken_graph() {
    let lab = Lab::new("broken-graph");
    let text = fs::read_to_string(lab.project.folder.join("graphs/main.json"))
        .unwrap()
        .replace(
            r#""inputs": { "x": { "node": "emb", "port": "out" } }"#,
            r#""inputs": { "x": { "node": "emb", "port": "nothing" } }"#,
        );
    let graph = Graph::from_json(text.as_bytes()).unwrap();
    let error = lab.core.check_graph(&lab.project, &graph).unwrap_err();
    let CoreError::Worker(failure) = &error else {
        panic!("{error:?}");
    };
    assert_eq!(failure.code, "EL-API-234", "{failure}");
    assert_eq!(
        failure.node.as_ref().map(|node| node.as_str()),
        Some("hidden")
    );
    let fine =
        Graph::from_json(&fs::read(lab.project.folder.join("graphs/main.json")).unwrap()).unwrap();
    let report = lab.core.check_graph(&lab.project, &fine).unwrap();
    assert_eq!(report.outputs, ["f32[batch, 16, 256]"]);
}

/// The graph of the template with every `before` of `changes` in its file replaced.
fn graph_with(lab: &Lab, changes: &[(&str, &str)]) -> Graph {
    let mut text = fs::read_to_string(lab.project.folder.join("graphs/main.json")).unwrap();
    for (before, after) in changes {
        assert!(text.contains(before), "{before}");
        text = text.replace(before, after);
    }
    Graph::from_json(text.as_bytes()).unwrap()
}

/// What `report` knows of each node: its id, the types of its outputs and its numbers.
fn known(report: &CheckSummary) -> Vec<(&str, String, u64)> {
    let types = |node: &NodeSummary| {
        let named = node.outputs.iter();
        let named = named.map(|(name, kind)| format!("{name}: {kind}"));
        named.collect::<Vec<_>>().join(", ")
    };
    let nodes = report.nodes.iter();
    nodes
        .map(|node| (node.node.as_str(), types(node), node.parameter_count))
        .collect()
}

/// The numbers of all nodes `report` knows together.
fn together(report: &CheckSummary) -> u64 {
    report.nodes.iter().map(|node| node.parameter_count).sum()
}

#[test]
fn a_check_tells_the_shapes_and_the_numbers_of_every_node() {
    let lab = Lab::new("shapes");
    let report = lab
        .core
        .check_graph(&lab.project, &graph_with(&lab, &[]))
        .unwrap();
    let node = |id: &'static str, kind: &str, numbers: u64| (id, format!("out: {kind}"), numbers);
    // How many sequences come together only a recipe says.
    assert_eq!(
        known(&report),
        [
            node("ids", "i64[batch, 16]", 0),
            node("emb", "f32[batch, 16, 32]", 256 * 32),
            node("hidden", "f32[batch, 16, 64]", 32 * 64 + 64),
            node("act", "f32[batch, 16, 64]", 0),
            node("narrow", "f32[batch, 16, 32]", 64 * 32 + 32),
            node("scores", "f32[batch, 16, 256]", 32 * 256 + 256),
        ]
    );
    assert_eq!(report.parameter_count, together(&report));
    assert_eq!(report.outputs, ["f32[batch, 16, 256]"]);
    assert!(report.problems.is_empty(), "{:?}", report.problems);

    // With a recipe the number of sequences is known, and the numbers are the same.
    let recipe = lab.recipe("recipes/default.json");
    let run = lab.core.check(&lab.project, &recipe).unwrap();
    assert_eq!(known(&run)[5].1, "out: f32[8, 16, 256]");
    assert_eq!(run.parameter_count, report.parameter_count);
    assert_eq!(together(&run), together(&report));
}

#[test]
fn a_graph_with_problems_tells_all_of_them_and_what_is_known_all_the_same() {
    let lab = Lab::new("survey");
    // The first layer reads an output nobody has, and the last one lost its only setting.
    let graph = graph_with(
        &lab,
        &[
            (
                r#""x": { "node": "emb", "port": "out" }"#,
                r#""x": { "node": "emb", "port": "nothing" }"#,
            ),
            (r#""params": { "vocab": 256 }"#, r#""params": {}"#),
        ],
    );
    let report = lab.core.survey_graph(&lab.project, &graph).unwrap();
    let ids: Vec<&str> = known(&report).iter().map(|(id, ..)| *id).collect();
    assert_eq!(ids, ["ids", "emb"]);
    assert_eq!(report.parameter_count, 256 * 32);
    assert!(report.outputs.is_empty(), "{:?}", report.outputs);
    let told: Vec<_> = report
        .problems
        .iter()
        .map(|problem| {
            let node = problem.failure.node.as_ref().unwrap();
            let values = problem.values.iter();
            let values = values.map(|(name, value)| format!("{name}={value}"));
            (
                problem.failure.code.as_str(),
                node.as_str(),
                values.collect::<Vec<_>>().join(" "),
            )
        })
        .collect();
    assert_eq!(
        told,
        [
            (
                "EL-API-234",
                "hidden",
                "from=emb input=x port=nothing".to_owned()
            ),
            (
                "EL-API-214",
                "scores",
                "block=std.head param=vocab".to_owned()
            ),
        ]
    );
    // Whoever wants a graph that runs gets the first of them.
    let CoreError::Worker(first) = lab.core.check_graph(&lab.project, &graph).unwrap_err() else {
        panic!("the worker names the problem");
    };
    assert_eq!(first, report.problems[0].failure);
}

#[test]
fn a_table_two_nodes_share_counts_once() {
    let lab = Lab::new("shared-table");
    let graph = br#"{
      "schema_version": 1,
      "name": "tied",
      "nodes": [
        { "id": "ids", "block": "std.input_ids", "params": { "vocab": 256, "context": 16 } },
        {
          "id": "emb",
          "block": "std.tied_embedding",
          "inputs": { "x": { "node": "ids", "port": "out" } },
          "params": { "vocab": 256, "width": 32 }
        },
        {
          "id": "lin",
          "block": "std.linear",
          "inputs": { "x": { "node": "emb", "port": "out" } },
          "params": { "width": 32 }
        },
        {
          "id": "head",
          "block": "std.tied_head",
          "inputs": {
            "x": { "node": "lin", "port": "out" },
            "table": { "node": "emb", "port": "table" }
          }
        }
      ],
      "outputs": [{ "node": "head", "port": "out" }]
    }"#;
    lab.write("graphs/tied.json", graph);
    let mut recipe = lab.recipe("recipes/default.json");
    recipe.graph = "graphs/tied.json".to_owned();
    for report in [
        lab.core
            .check_graph(&lab.project, &Graph::from_json(graph).unwrap())
            .unwrap(),
        // Here the engine counts the numbers it made.
        lab.core.check(&lab.project, &recipe).unwrap(),
    ] {
        let numbers: Vec<(&str, u64)> = known(&report)
            .iter()
            .map(|(id, _, numbers)| (*id, *numbers))
            .collect();
        assert_eq!(
            numbers,
            [
                ("ids", 0),
                ("emb", 256 * 32),
                ("lin", 32 * 32 + 32),
                ("head", 0)
            ]
        );
        assert_eq!(report.parameter_count, together(&report));
    }
}

#[test]
fn a_formula_block_of_the_project_trains_inside_a_graph() {
    let lab = Lab::new("formula-run");
    lab.write("blocks/my.leaky.toml", LEAKY.as_bytes());
    let graph = fs::read_to_string(lab.project.folder.join("graphs/main.json"))
        .unwrap()
        .replace("\"block\": \"std.gelu\"", "\"block\": \"my.leaky\"");
    lab.write("graphs/leaky.json", graph.as_bytes());
    let mut recipe = lab.recipe("recipes/default.json");
    recipe.graph = "graphs/leaky.json".to_owned();
    recipe.steps = 5;
    lab.write("recipes/leaky.json", &recipe.to_json().unwrap());
    let recipe = lab.recipe("recipes/leaky.json");
    lab.core.check(&lab.project, &recipe).unwrap();
    let job = lab.start(&recipe, None);
    let (events, end) = finish(&job);
    assert_eq!(end, JobEnd::Finished, "{events:?}");
    let run = lab.run_path(job.run_id());
    let manifest = RunManifest::from_json(&fs::read(run.join("manifest.json")).unwrap()).unwrap();
    assert_eq!(manifest.blocks.len(), 1);
    assert_eq!(manifest.blocks[0].id.as_str(), "my.leaky");
    assert_eq!(manifest.blocks[0].file, "blocks/my.leaky.toml");
    assert_eq!(
        fs::read(run.join("blocks/my.leaky.toml")).unwrap(),
        LEAKY.as_bytes()
    );
    assert_eq!(
        manifest.blocks[0].sha256,
        easylabs_ir::fingerprint(LEAKY.as_bytes())
    );
}
