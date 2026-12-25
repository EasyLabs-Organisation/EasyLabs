//! Graphs and recipes from the graph formats and the classic graphs.

mod common;

use common::{limits, put, sample, scratch, sorted};
use easylabs_ir::{Hardware, ParamValue, SafetyProfile, order};
use easylabs_legacy_import::{
    ADAMW_BLOCK, CLASSIC_FORMAT, LegacyError, MigrationOptions, RecipeTargets, SGD_BLOCK,
    import_classic, import_graph, migrate, recipes_from_graph,
};
use serde_json::{Value, json};

fn targets() -> RecipeTargets {
    RecipeTargets {
        graph: "graphs/model.json".to_owned(),
        data: "data/text.json".to_owned(),
        sft_data: "data/pairs.json".to_owned(),
    }
}

fn ir_limits() -> easylabs_ir::Limits {
    SafetyProfile::Standard.limits(&Hardware { memory_mib: 16_384 })
}

fn tensor_graph() -> Value {
    json!({
        "schema": "easy-labs-tensor-graph-v1",
        "batch": 12,
        "context": 16,
        "vocab": 16,
        "nodes": [
            {"id": "tokens", "op": "input_ids", "inputs": [], "options": {}},
            {"id": "layer_01", "op": "embedding", "inputs": ["tokens"], "options": {"width": 8}},
            {"id": "layer_02", "op": "head", "inputs": ["layer_01"], "options": {}}
        ],
        "output": "layer_02"
    })
}

fn lr_of(recipe: &easylabs_ir::Recipe) -> Option<f64> {
    match recipe.schedule.params.get("lr") {
        Some(ParamValue::Float(rate)) => Some(*rate),
        _ => None,
    }
}

#[test]
fn an_architecture_sample_gives_a_graph_and_a_recipe() {
    let file = sample("architektur/Beispiel_Transformer.json");
    let graph = import_graph(&file, &limits()).expect("graph");
    assert_eq!(graph.graph.nodes.len(), 7, "the token input and six layers");
    assert!(graph.report.is_complete());
    assert_eq!(graph.report.elsewhere_fields(), ["training"]);
    order(&graph.graph, &ir_limits().graph).expect("a valid graph");

    let recipes = recipes_from_graph(&file, None, &targets()).expect("recipe");
    assert_eq!(recipes.recipes.len(), 1);
    let recipe = &recipes.recipes[0].recipe;
    assert_eq!((recipe.steps, recipe.batch, recipe.seed), (50, 12, 17));
    assert_eq!(lr_of(recipe), Some(0.004));
    assert_eq!(recipe.optimizer.id.as_str(), ADAMW_BLOCK);
    assert_eq!(recipe.graph, "graphs/model.json");
    recipe.check(&ir_limits()).expect("a valid recipe");
    assert_eq!(recipes.report.lost_fields(), ["(gradient clipping)"]);
    assert_eq!(
        sorted(recipes.report.elsewhere_fields()),
        ["context", "layers", "name", "vocab"]
    );
    assert!(
        recipes
            .report
            .assumed_fields()
            .contains(&"training.optimizer")
    );
}

#[test]
fn every_real_architecture_sample_is_read() {
    for file in [
        "architektur/Beispiel_GRU.json",
        "architektur/Lauf_Transformer_A01/architecture.json",
    ] {
        let value = sample(file);
        import_graph(&value, &limits()).expect(file);
        recipes_from_graph(&value, None, &targets()).expect(file);
    }
}

#[test]
fn an_own_activation_of_the_algorithm_workshop_stays_a_legacy_block() {
    let value = sample("algorithmen/Graph_A.json");
    let graph = import_graph(&value, &limits()).expect("graph");
    let node = &graph.graph.nodes[6];
    assert_eq!(node.block.as_str(), "legacy.custom_activation");
    assert_eq!(
        node.params.get("expression"),
        Some(&ParamValue::Text("x + 0.2*tanh(x)".to_owned()))
    );
    let mut broken = value.clone();
    broken["layers"][5]["options"] = json!({"expression": {"nested": true}});
    let error = import_graph(&broken, &limits()).expect_err("an option that is an object");
    assert_eq!(error.code(), "EL-LEGACY-008", "{error}");
}

#[test]
fn a_damaged_architecture_gives_no_recipe() {
    let mut file = sample("architektur/Beispiel_GRU.json");
    for (field, value) in [
        ("optimizer", json!("lion")),
        ("lr", json!(0)),
        ("steps", json!(0)),
        ("batch", json!(-3)),
        ("seed", json!("17")),
        ("steps", json!(1e300)),
    ] {
        let original = file["training"][field].clone();
        file["training"][field] = value;
        let error = recipes_from_graph(&file, None, &targets()).expect_err(field);
        assert_eq!(error.code(), "EL-LEGACY-005", "{field}: {error}");
        file["training"][field] = original;
    }
    file["training"]["momentum"] = json!(0.9);
    let recipes =
        recipes_from_graph(&file, None, &targets()).expect("an unknown field is reported");
    assert!(recipes.report.lost_fields().contains(&"training.momentum"));
}

#[test]
fn a_tensor_graph_needs_its_sgd_recipe() {
    let graph = tensor_graph();
    let alone = recipes_from_graph(&graph, None, &targets()).expect("no recipe");
    assert!(alone.recipes.is_empty());
    assert_eq!(alone.report.lost_fields(), ["batch"]);

    let sgd = json!({
        "schema": "easylabs-graph-sgd-recipe-v1",
        "seed": 7,
        "pre_updates": 40,
        "sft_updates": 12,
        "learning_rate": 0.05
    });
    let both = recipes_from_graph(&graph, Some(&sgd), &targets()).expect("two recipes");
    let stages: Vec<&str> = both
        .recipes
        .iter()
        .map(|stage| stage.stage.as_str())
        .collect();
    assert_eq!(stages, ["pretraining", "sft"]);
    let sft = &both.recipes[1].recipe;
    assert_eq!(
        (sft.steps, sft.batch, sft.seed),
        (12, 1, 7),
        "the old graph trainer took one row per update"
    );
    assert_eq!(sft.data, "data/pairs.json");
    assert_eq!(sft.optimizer.id.as_str(), SGD_BLOCK);
    assert_eq!(both.report.lost_fields(), ["batch", "(stage order)"]);
    for stage in &both.recipes {
        stage.recipe.check(&ir_limits()).expect("a valid recipe");
    }

    let graph_import = import_graph(&graph, &limits()).expect("graph");
    assert_eq!(graph_import.report.elsewhere_fields(), ["batch"]);
    assert_eq!(graph_import.report.assumed_fields(), ["(name)"]);
}

#[test]
fn a_platform_project_loses_only_its_mode() {
    let file = sample("plattform/beispiel_plattform.json");
    let graph = import_graph(&file, &limits()).expect("graph");
    assert_eq!(graph.report.lost_fields(), ["mode"]);
    let recipes = recipes_from_graph(&file, None, &targets()).expect("no training");
    assert!(recipes.recipes.is_empty());
    assert_eq!(recipes.report.lost_fields(), ["mode"]);
}

#[test]
fn the_real_classic_graph_is_carried_over() {
    let file = sample("classic/Qwen_Beispielprojekt.json");
    let graph = import_graph(&file, &limits()).expect("classic graph");
    assert_eq!(graph.report.format, CLASSIC_FORMAT);
    assert!(graph.report.is_complete(), "{:?}", graph.report.lost);
    let blocks: Vec<&str> = graph
        .graph
        .nodes
        .iter()
        .map(|node| node.block.as_str())
        .collect();
    assert_eq!(
        blocks,
        [
            "legacy.classic_input",
            "legacy.classic_model",
            "legacy.classic_output"
        ]
    );
    let model = &graph.graph.nodes[1];
    assert_eq!(model.params.get("frozen"), Some(&ParamValue::Bool(true)));
    assert_eq!(
        model.params.get("label"),
        Some(&ParamValue::Text("Qwen 3.5 lokal".to_owned()))
    );
    assert_eq!(model.inputs["in_1"].node.as_str(), "eingabe");
    assert_eq!(graph.graph.outputs[0].node.as_str(), "ausgabe");
    order(&graph.graph, &ir_limits().graph).expect("a valid graph");
}

#[test]
fn a_classic_graph_names_exactly_the_fields_it_does_not_carry() {
    let file = json!({
        "name": "Rechnen",
        "nodes": [
            {"id": "a", "kind": "input", "label": "Zahl", "config": {"value": 3, "list": [1, 2], "empty": null, "ratio": 0.5}, "code": "print(1)", "x": 1},
            {"id": "b", "kind": "output", "label": "Ergebnis", "config": {}, "code": ""}
        ],
        "edges": [{"from": "a", "to": "b", "weight": 2}],
        "version": "0.2"
    });
    let graph = import_classic(&file, &limits()).expect("graph");
    assert_eq!(
        sorted(graph.report.lost_fields()),
        [
            "edges[0].weight",
            "nodes[0].code",
            "nodes[0].config.empty",
            "nodes[0].config.list",
            "nodes[0].x",
            "version"
        ]
    );
    let first = &graph.graph.nodes[0];
    assert_eq!(first.params.get("value"), Some(&ParamValue::Int(3)));
    assert_eq!(first.params.get("ratio"), Some(&ParamValue::Float(0.5)));
}

#[test]
fn a_damaged_classic_graph_is_refused() {
    let node = |id: &str, kind: &str| json!({"id": id, "kind": kind, "label": id, "config": {}, "code": ""});
    let cases = [
        json!({"name": "", "nodes": [], "edges": []}),
        json!({"name": "x", "nodes": [node("a", "laser")], "edges": []}),
        json!({"name": "x", "nodes": [node("a", "input"), node("a", "output")], "edges": []}),
        json!({"name": "x", "nodes": [node("a", "input")], "edges": [{"from": "a", "to": "z"}]}),
        json!({"name": "x", "nodes": [node("a", "input")], "edges": [{"from": "a", "to": "a"}]}),
        json!({"name": "x", "nodes": [node("a", "input"), node("b", "output")], "edges": [{"from": "a", "to": "b"}, {"from": "a", "to": "b"}]}),
        json!({"name": "x", "nodes": "none", "edges": []}),
        json!({"name": "x", "nodes": [{"kind": "input"}], "edges": []}),
        json!([1, 2, 3]),
    ];
    for case in cases {
        let error = import_classic(&case, &limits()).expect_err("refused");
        assert_eq!(error.code(), "EL-LEGACY-005", "{case}: {error}");
    }
}

#[test]
fn hostile_classic_graphs_do_not_crash() {
    let long = "x".repeat(limits().max_text_bytes + 1);
    let file = json!({
        "name": "feindlich",
        "nodes": [
            {"id": "../../etc", "kind": "input", "label": long, "config": {"big": 18_446_744_073_709_551_615_u64, "huge": 1e308, "bad key": 1, "deep": [[[[[]]]]]}, "code": ""},
            {"id": "..__etc", "kind": "output", "label": "", "config": {}, "code": ""},
            {"id": "CON", "kind": "math", "label": "", "config": {}, "code": ""}
        ],
        "edges": [{"from": "../../etc", "to": "..__etc"}]
    });
    let graph = import_classic(&file, &limits()).expect("read with losses");
    let ids: Vec<&str> = graph
        .graph
        .nodes
        .iter()
        .map(|node| node.id.as_str())
        .collect();
    assert_eq!(ids, ["_.._.._etc", "_..__etc", "CON"]);
    assert!(graph.report.assumed_fields().contains(&"nodes[0].id"));
    let lost = graph.report.lost_fields();
    for field in [
        "nodes[0].label",
        "nodes[0].config.big",
        // A key that is not a plain name is written in brackets, as everywhere else.
        "nodes[0].config[\"bad key\"]",
        "nodes[0].config.deep",
    ] {
        assert!(lost.contains(&field), "{field} in {lost:?}");
    }
    assert_eq!(
        graph.graph.nodes[0].params.get("huge"),
        Some(&ParamValue::Float(1e308))
    );
    let error: LegacyError = import_classic(
        &json!({"name": "x", "nodes": [{"id": 5, "kind": "input"}], "edges": []}),
        &limits(),
    )
    .expect_err("an id of the wrong type");
    assert_eq!(error.code(), "EL-LEGACY-005");
}

/// 4,096 nodes whose ids all become `n___`: each gets the next free number of that base,
/// `n____2` and so on, without trying every number taken before (counted in a test of the
/// module `classic`; this one does not measure time).
#[test]
fn many_ids_that_become_the_same_identifier_are_numbered_in_linear_time() {
    let marks = [
        '!', '?', '#', '$', '%', '&', '*', '+', ',', ':', ';', '<', '=', '>', '@', '~',
    ];
    let mut nodes = Vec::new();
    for a in marks {
        for b in marks {
            for c in marks {
                nodes.push(json!({
                    "id": format!("n{a}{b}{c}"),
                    "kind": "input",
                    "label": "a",
                    "config": {},
                    "code": ""
                }));
            }
        }
    }
    let file = json!({"name": "many", "nodes": nodes, "edges": []});
    let graph = import_classic(&file, &limits()).expect("graph");
    let ids: std::collections::BTreeSet<&str> = graph
        .graph
        .nodes
        .iter()
        .map(|node| node.id.as_str())
        .collect();
    assert_eq!(ids.len(), 4096);
    assert!(ids.contains("n___"));
    assert!(ids.contains("n____2"));
    assert!(ids.contains("n____4096"));
}

/// A graph file that the migration writes is one the project accepts: what
/// [`easylabs_ir::order`] refuses is a problem of the old file, not a new file.
#[test]
fn a_graph_easylabs_would_refuse_is_a_problem_and_not_a_file() {
    let valid = sample("classic/Qwen_Beispielprojekt.json");
    let mut named = valid.clone();
    named["name"] = json!("Demo\u{1b}[2J");
    let mut circle = valid.clone();
    let back = json!({"from": "qwen", "to": "eingabe"});
    circle["edges"].as_array_mut().unwrap().push(back);
    let mut few = limits();
    few.max_nodes = 2;
    for (graph, limits, code) in [
        (&named, limits(), "EL-IR-113"),
        (&circle, limits(), "EL-IR-112"),
        (&valid, few, "EL-IR-103"),
    ] {
        let old = scratch("refused-graph-old");
        let new = scratch("refused-graph-new");
        put(&old, "graph.json", &serde_json::to_vec(graph).unwrap());
        let options = MigrationOptions {
            name: "Demo".to_owned(),
            logical_processors: Some(4),
        };
        let migration = migrate(&old, &new, &options, &limits).expect("migration");
        let file = &migration.files[0];
        assert!(!new.join("graphs/graph.json").exists(), "{file:?}");
        assert!(file.copied_to.is_some(), "{file:?}");
        assert_eq!(file.problems.len(), 1, "{file:?}");
        assert_eq!(file.problems[0].code, "EL-LEGACY-008");
        assert!(file.problems[0].message.contains(code), "{file:?}");
        assert!(!file.reports[0].is_complete(), "{file:?}");
        let _ = std::fs::remove_dir_all(old);
        let _ = std::fs::remove_dir_all(new);
    }
}
