//! The differences of two runs as a list and as one sentence.

mod common;

use common::*;
use easylabs_compare::{
    DiffArea, DiffOptions, DifferenceKind, ReportOptions, RunDiff, RunRecord, diff_runs,
};
use easylabs_ir::{BlockId, Graph, Node, NodeId, ParamValue, PortRef, Recipe};

const LOSSES: [f64; 4] = [2.0, 1.5, 1.2, 1.0];

fn run(id: &str, recipe: &Recipe) -> RunRecord {
    record(id, recipe, &graph(), &LOSSES)
}

fn diff(a: &RunRecord, b: &RunRecord) -> RunDiff {
    diff_runs(a, b, &DiffOptions { ignore_seed: false }, &compare_limits()).unwrap()
}

fn lr(recipe: &mut Recipe, value: f64) {
    recipe
        .optimizer
        .params
        .insert("lr".into(), ParamValue::Float(value));
}

#[test]
fn two_runs_that_differ_only_in_the_learning_rate_say_so() {
    let mut other = recipe();
    lr(&mut other, 0.003);
    let diff = diff(&run("a", &recipe()), &run("b", &other));
    assert_eq!(
        diff.describe(&ReportOptions::standard()),
        "These two runs differ only in the learning rate (0.001 against 0.003)."
    );
    let list = diff.differences(&ReportOptions::standard());
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].area, DiffArea::Optimizer);
    assert_eq!(list[0].kind, DifferenceKind::Changed);
    assert_eq!(list[0].old.as_deref(), Some("0.001"));
    assert_eq!(list[0].new.as_deref(), Some("0.003"));
}

#[test]
fn several_differences_are_listed_in_a_fixed_order() {
    let mut other = recipe();
    other.seed = 2;
    lr(&mut other, 0.003);
    other
        .optimizer
        .params
        .insert("weight_decay".into(), ParamValue::Float(0.02));
    let diff = diff(&run("a", &recipe()), &run("b", &other));
    assert_eq!(
        diff.describe(&ReportOptions::standard()),
        "These two runs differ in the seed (1 against 2), the learning rate (0.001 against \
         0.003) and the optimizer parameter \"weight_decay\" (0.01 against 0.02)."
    );
}

#[test]
fn a_long_list_is_cut_and_counted() {
    let mut other = recipe();
    other.seed = 2;
    other.batch = 16;
    other.checkpoint_every = 1;
    other.loss.id = BlockId::new("my.loss");
    lr(&mut other, 0.003);
    let diff = diff(&run("a", &recipe()), &run("b", &other));
    let mut options = ReportOptions::standard();
    options.max_listed_differences = 2;
    assert_eq!(
        diff.describe(&options),
        "These two runs differ in the batch size (8 against 16), the seed (1 against 2) and 3 more."
    );
    options.max_listed_differences = 0;
    assert_eq!(diff.describe(&options), "These two runs differ in 5 more.");
}

#[test]
fn runs_with_the_same_inputs_say_so() {
    let diff = diff(&run("a", &recipe()), &run("b", &recipe()));
    assert!(diff.is_empty());
    assert_eq!(
        diff.describe(&ReportOptions::standard()),
        "These two runs have the same recipe, graph, data and environment."
    );
}

#[test]
fn the_learning_rate_of_the_schedule_is_worded_apart() {
    let mut before = recipe();
    before
        .schedule
        .params
        .insert("base_lr".into(), ParamValue::Float(0.1));
    let mut after = before.clone();
    after
        .schedule
        .params
        .insert("base_lr".into(), ParamValue::Float(0.2));
    let diff = diff(&run("a", &before), &run("b", &after));
    assert_eq!(
        diff.describe(&ReportOptions::standard()),
        "These two runs differ only in the learning rate of the schedule (0.1 against 0.2)."
    );
    // Without the name on the list it is a parameter like any other.
    let mut options = ReportOptions::standard();
    options.learning_rate_names.clear();
    assert_eq!(
        diff.describe(&options),
        "These two runs differ only in the schedule parameter \"base_lr\" (0.1 against 0.2)."
    );
}

#[test]
fn added_and_removed_things_are_worded_as_such() {
    let mut other = recipe();
    other.optimizer.params.remove("weight_decay");
    other
        .optimizer
        .params
        .insert("beta1".into(), ParamValue::Float(0.9));
    let diff = diff(&run("a", &recipe()), &run("b", &other));
    assert_eq!(
        diff.describe(&ReportOptions::standard()),
        "These two runs differ in the optimizer parameter \"beta1\" (added: 0.9) and the \
         optimizer parameter \"weight_decay\" (removed: 0.01)."
    );
}

#[test]
fn a_graph_change_is_worded_node_by_node() {
    let mut other: Graph = graph();
    other.nodes[2].inputs.insert(
        "x".into(),
        PortRef {
            node: NodeId::new("ln"),
            port: "out".into(),
        },
    );
    other.nodes.push(Node {
        id: NodeId::new("ln"),
        block: BlockId::new("std.layernorm"),
        inputs: [(
            "x".to_owned(),
            PortRef {
                node: NodeId::new("emb"),
                port: "out".into(),
            },
        )]
        .into_iter()
        .collect(),
        params: Default::default(),
    });
    other.nodes[1]
        .params
        .insert("width".into(), ParamValue::Int(32));
    let a = record("a", &recipe(), &graph(), &LOSSES);
    let b = record("b", &recipe(), &other, &LOSSES);
    let diff = diff(&a, &b);
    let sentence = diff.describe(&ReportOptions::standard());
    assert_eq!(
        sentence,
        "These two runs differ in the block \"ln\" (added: std.layernorm), the parameter \
         \"width\" of block \"emb\" (16 against 32), the input \"x\" of block \"head\" \
         (emb:out against ln:out) and the input \"x\" of block \"ln\" (added: emb:out)."
    );
    // The list of the view has all four, graph differences first in the order of ids.
    let list = diff.differences(&ReportOptions::standard());
    assert_eq!(list.len(), 4);
    assert!(list.iter().all(|item| item.area == DiffArea::Graph));
}

#[test]
fn data_engine_and_block_sources_are_named() {
    let a = record_with("a", &recipe(), &graph(), &LOSSES, |manifest| {
        manifest.blocks = vec![block_source("my.loss", SHA_A)];
    });
    let b = record_with("b", &recipe(), &graph(), &LOSSES, |manifest| {
        manifest.dataset_sha256 = SHA_B.into();
        manifest.engine.version = "0.23.0".into();
        manifest.blocks = vec![block_source("my.loss", SHA_B)];
    });
    let diff = diff(&a, &b);
    assert_eq!(
        diff.describe(&ReportOptions::standard()),
        "These two runs differ in the engine version (0.22.1 against 0.23.0), the fingerprint \
         of the data (0123456789ab against fedcba987654) and the source of block \"my.loss\" \
         (0123456789ab against fedcba987654)."
    );
    let areas: Vec<DiffArea> = diff
        .differences(&ReportOptions::standard())
        .iter()
        .map(|item| item.area)
        .collect();
    assert_eq!(
        areas,
        [
            DiffArea::Environment,
            DiffArea::Data,
            DiffArea::BlockSources
        ]
    );
}

#[test]
fn numbers_are_written_in_their_shortest_exact_form() {
    let mut before = recipe();
    before
        .schedule
        .params
        .insert("a".into(), ParamValue::Int(1));
    before
        .schedule
        .params
        .insert("b".into(), ParamValue::Float(3.0));
    before
        .schedule
        .params
        .insert("c".into(), ParamValue::Float(0.0000001));
    before
        .schedule
        .params
        .insert("d".into(), ParamValue::Bool(true));
    let mut after = before.clone();
    after
        .schedule
        .params
        .insert("a".into(), ParamValue::Float(1.0));
    after
        .schedule
        .params
        .insert("b".into(), ParamValue::Float(1e300));
    after
        .schedule
        .params
        .insert("c".into(), ParamValue::Float(0.1 + 0.2));
    after
        .schedule
        .params
        .insert("d".into(), ParamValue::Text("false".into()));
    let diff = diff(&run("a", &before), &run("b", &after));
    let list = diff.differences(&ReportOptions::standard());
    let pairs: Vec<(&str, &str)> = list
        .iter()
        .map(|item| (item.old.as_deref().unwrap(), item.new.as_deref().unwrap()))
        .collect();
    assert_eq!(
        pairs,
        [
            ("1", "1.0"),
            ("3.0", "1e300"),
            ("1e-7", "0.30000000000000004"),
            ("true", "false")
        ]
    );
}

#[test]
fn text_from_a_file_is_cleaned_and_cut() {
    let mut before = recipe();
    before.schedule.params.insert(
        "note".into(),
        ParamValue::Text("line one\nline two\u{1b}[0m".into()),
    );
    let mut after = before.clone();
    after
        .schedule
        .params
        .insert("note".into(), ParamValue::Text("x".repeat(500)));
    let diff = diff(&run("a", &before), &run("b", &after));
    let mut options = ReportOptions::standard();
    options.max_text_chars = 10;
    let list = diff.differences(&options);
    assert_eq!(list[0].old.as_deref(), Some("line one l..."));
    assert_eq!(list[0].new.as_deref(), Some("xxxxxxxxxx..."));
    // The structured diff keeps the exact values.
    let exact = &diff.recipe.blocks[0].params[0];
    assert!(format!("{exact:?}").contains("line one\\nline two"));
}

#[test]
fn the_run_diff_serializes_and_reads_back() {
    let mut other = recipe();
    lr(&mut other, 0.003);
    let diff = diff(&run("a", &recipe()), &run("b", &other));
    let json = serde_json::to_string(&diff).unwrap();
    assert!(json.contains(r#""schema_version":1"#));
    let again: RunDiff = serde_json::from_str(&json).unwrap();
    assert_eq!(again, diff);
}
