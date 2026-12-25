//! What an adapter is bound to: exactly the model it was trained on, graph and numbers;
//! the model under an attached adapter changes in no way; a loaded adapter is the one the
//! recipe asks for; targets that choose a matrix twice are refused; weight decay reaches
//! the adapter and never the model under it.

mod common;

use common::{
    Scratch, Setup, Task, bits, block_use, checked,
    lora::{Tensors, model_part, refused_with, same_names, source, spec, with_changed_tensor},
    mlp, parameters_of, read, train, transformer_block, with_edited_header,
};
use easylabs_api::Session;
use easylabs_ir::{Graph, LoraSpec, ParamValue, PortRef, PreferenceSpec};
use std::fs;

/// The reference graph without attention, with its activation left out: `l1` feeds `l2`
/// directly. It has the same trainable tensors, with the same names and shapes.
fn mlp_without_activation() -> Graph {
    let mut graph = mlp();
    graph.nodes.retain(|node| node.id.as_str() != "act");
    for node in &mut graph.nodes {
        if node.id.as_str() == "l2" {
            node.inputs.insert(
                "x".to_owned(),
                PortRef {
                    node: "l1".into(),
                    port: "out".to_owned(),
                },
            );
        }
    }
    graph
}

/// The reference graph with one transformer block, with `heads` heads in its attention.
fn transformer_with_heads(heads: i64) -> Graph {
    let mut graph = transformer_block();
    for node in &mut graph.nodes {
        if node.id.as_str() == "attn" {
            node.params
                .insert("heads".to_owned(), ParamValue::Int(heads));
        }
    }
    graph
}

/// A session of `graph` with the numbers of `model` in its trainable tensors.
fn with_numbers(graph: Graph, model: &Tensors) -> Box<dyn Session> {
    let mut session = Setup::new(graph).cpu();
    session
        .load_weights(&mut source(model), &same_names(model.keys()))
        .unwrap();
    session
}

/// A session of `graph` trained for two steps with `adapter`, the numbers of the model
/// under it and the path of its adapter file in `scratch`.
fn trained(
    graph: Graph,
    adapter: &LoraSpec,
    scratch: &Scratch,
    name: &str,
) -> (Box<dyn Session>, Tensors, std::path::PathBuf) {
    let mut session = Setup::new(graph).cpu();
    let model = model_part(&parameters_of(session.as_ref()));
    session.adapt(adapter).unwrap();
    train(session.as_mut(), &mut Task::new(5), 2);
    let path = scratch.file(name);
    session.save_adapter(&path).unwrap();
    (session, model, path)
}

#[test]
fn an_adapter_belongs_to_the_graph_it_was_trained_on_not_merely_to_its_numbers() {
    let scratch = Scratch::new("lora-graph");
    let cases = [
        (
            "without the activation",
            mlp(),
            mlp_without_activation(),
            spec(2, 4.0, &["l1/weight", "l2/weight"]),
        ),
        (
            "with two heads instead of four",
            transformer_block(),
            transformer_with_heads(2),
            spec(2, 4.0, &["attn/query", "attn/value"]),
        ),
        (
            "under another name",
            mlp(),
            Graph {
                name: "another-name".to_owned(),
                ..mlp()
            },
            spec(1, 2.0, &["l1/weight"]),
        ),
    ];
    for (case, original, other, adapter) in cases {
        let (_, model, path) = trained(original.clone(), &adapter, &scratch, case);

        // The same numbers in another graph: refused, and the session is as it was.
        let mut elsewhere = with_numbers(other, &model);
        let error = elsewhere
            .load_adapter(checked(&path), &adapter)
            .unwrap_err();
        refused_with(&error, "EL-API-405", "EL-ENGINE-412");
        assert!(error.to_string().contains("graph"), "{case}: {error}");
        assert_eq!(elsewhere.parameter_count().unwrap().frozen, 0, "{case}");

        // The same numbers in the same graph: taken.
        let mut same = with_numbers(original, &model);
        same.load_adapter(checked(&path), &adapter).unwrap();
    }
}

#[test]
fn an_adapter_file_without_a_graph_is_refused_with_its_reason() {
    let scratch = Scratch::new("lora-old-file");
    let adapter = spec(2, 4.0, &["l1/weight", "l2/weight"]);
    let (_, model, path) = trained(mlp(), &adapter, &scratch, "adapter");
    // The first version of the format names the numbers of the model under the adapter,
    // not its graph.
    let old = with_edited_header(&read(&path), |_, entry| {
        entry["schema_version"] = 1.into();
        entry.as_object_mut().unwrap().remove("graph");
    });
    let old_path = scratch.file("old");
    fs::write(&old_path, old).unwrap();
    let mut session = with_numbers(mlp(), &model);
    let error = session
        .load_adapter(checked(&old_path), &adapter)
        .unwrap_err();
    refused_with(&error, "EL-API-405", "EL-ENGINE-415");
    assert!(
        error.to_string().contains("version 1") && error.to_string().contains("graph"),
        "{error}"
    );
    assert_eq!(session.parameter_count().unwrap().frozen, 0);
}

/// Requires the model under the adapter of `session` to hold exactly `model`.
fn model_is(session: &dyn Session, model: &Tensors, what: &str) {
    let now = model_part(&parameters_of(session));
    assert_eq!(now.len(), model.len(), "{what}");
    for (name, (_, values)) in model {
        assert_eq!(bits(&now[name].1), bits(values), "{what}: {name}");
    }
}

#[test]
fn no_way_changes_the_model_under_an_attached_adapter() {
    let scratch = Scratch::new("lora-base");
    let adapter = spec(2, 4.0, &["l1/weight", "l2/weight"]);
    let setup = Setup::new(mlp()).with_adamw();
    let first = model_part(&parameters_of(setup.cpu().as_ref()));
    let mut other_setup = Setup::new(mlp()).with_adamw();
    other_setup.seed = 18;
    let second = model_part(&parameters_of(other_setup.cpu().as_ref()));
    let attached = |model: &Tensors| {
        let mut session = setup.cpu();
        session
            .load_weights(&mut source(model), &same_names(model.keys()))
            .unwrap();
        session.adapt(&adapter).unwrap();
        session
    };

    // A checkpoint of the same run on another model under the same adapter.
    let mut on_second = attached(&second);
    train(on_second.as_mut(), &mut Task::new(3), 2);
    let foreign = scratch.file("foreign");
    on_second.save(&foreign).unwrap();
    let mut session = attached(&first);
    let error = session.load(checked(&foreign)).unwrap_err();
    refused_with(&error, "EL-API-405", "EL-ENGINE-028");
    assert!(error.to_string().contains("under the adapter"), "{error}");
    model_is(session.as_ref(), &first, "checkpoint of another model");
    assert_eq!(session.steps_done(), 0);

    // A checkpoint of this very run with one number of the model changed.
    let mut own = attached(&first);
    train(own.as_mut(), &mut Task::new(3), 2);
    let saved = scratch.file("own");
    own.save(&saved).unwrap();
    let nudged = with_changed_tensor(&saved, "l2/weight", |data| data[4] ^= 1);
    let nudged_path = scratch.file("nudged");
    fs::write(&nudged_path, nudged).unwrap();
    let error = session.load(checked(&nudged_path)).unwrap_err();
    refused_with(&error, "EL-API-405", "EL-ENGINE-028");
    assert!(error.to_string().contains("l2/weight"), "{error}");
    model_is(session.as_ref(), &first, "changed checkpoint");
    // The checkpoint as it was written continues the run.
    session.load(checked(&saved)).unwrap();
    assert_eq!(session.steps_done(), 2);
    model_is(session.as_ref(), &first, "own checkpoint");

    // Weights from outside, a second adapter, an adapter file, freezing, merging, steps
    // with weight decay and steps on preference pairs leave the model as it is.
    let mut session = attached(&first);
    let error = session
        .load_weights(&mut source(&second), &same_names(second.keys()))
        .unwrap_err();
    refused_with(&error, "EL-API-408", "EL-ENGINE-411");
    let error = session.adapt(&adapter).unwrap_err();
    refused_with(&error, "EL-API-408", "EL-ENGINE-409");
    let adapter_path = scratch.file("adapter");
    on_second.save_adapter(&adapter_path).unwrap();
    let error = session
        .load_adapter(checked(&adapter_path), &adapter)
        .unwrap_err();
    refused_with(&error, "EL-API-408", "EL-ENGINE-409");
    let names: Vec<String> = first.keys().cloned().collect();
    session.freeze(&names).unwrap();
    session.merged_weights().unwrap();
    model_is(
        session.as_ref(),
        &first,
        "refused changes, freezing, merging",
    );
    train(session.as_mut(), &mut Task::new(4), 3);
    model_is(session.as_ref(), &first, "steps");

    let mut preferring = attached(&first);
    preferring.prefer(&PreferenceSpec { beta: 0.5 }).unwrap();
    let pairs = common::preference::random_pairs(6, 3, 32, 4, 4);
    let reference = preferring.preference_reference(&pairs).unwrap();
    for _ in 0..3 {
        preferring.train_preferences(&pairs, &reference).unwrap();
    }
    model_is(preferring.as_ref(), &first, "steps on preference pairs");
}

#[test]
fn weight_decay_reaches_the_adapter_and_never_the_model_under_it() {
    let mut setup = Setup::new(mlp());
    setup.optimizer = block_use("std.adamw", &[("weight_decay", ParamValue::Float(0.5))]);
    setup.schedule = block_use("std.constant", &[("lr", ParamValue::Float(0.1))]);
    let mut session = setup.cpu();
    let model = model_part(&parameters_of(session.as_ref()));
    session
        .adapt(&spec(2, 4.0, &["l1/weight", "l2/weight"]))
        .unwrap();
    let before = parameters_of(session.as_ref());
    train(session.as_mut(), &mut Task::new(9), 1);
    let after = parameters_of(session.as_ref());
    model_is(session.as_ref(), &model, "weight decay");
    // At the first step `B` holds zeros, so the loss has no derivative after `A`: AdamW
    // moves `A` by its weight decay alone, `A * (1 - lr * decay)`.
    for name in ["lora:l1/weight:a", "lora:l2/weight:a"] {
        for (old, new) in before[name].1.iter().zip(&after[name].1) {
            let expected = f64::from(*old) * (1.0 - 0.1 * 0.5);
            assert!(
                (f64::from(*new) - expected).abs() <= 2.5e-7 * expected.abs().max(1e-30),
                "{name}: {old} -> {new}, {expected} expected"
            );
        }
    }
}

#[test]
fn targets_that_choose_one_matrix_twice_are_refused() {
    let mut session = Setup::new(mlp()).cpu();
    let error = session
        .adapt(&spec(2, 4.0, &["l1/weight", "*/weight"]))
        .unwrap_err();
    refused_with(&error, "EL-API-408", "EL-ENGINE-414");
    let text = error.to_string();
    assert!(
        text.contains("l1/weight") && text.contains("0") && text.contains("1"),
        "{text}"
    );
    assert_eq!(session.parameter_count().unwrap().frozen, 0);
    // Targets that choose different matrices are taken.
    session
        .adapt(&spec(2, 4.0, &["l1/weight", "l2/weight"]))
        .unwrap();
}

#[test]
fn the_adapter_loaded_is_the_one_the_recipe_asks_for() {
    let scratch = Scratch::new("lora-recipe");
    let adapter = spec(2, 4.0, &["l1/weight", "l2/weight"]);
    let (_, model, path) = trained(mlp(), &adapter, &scratch, "adapter");
    let mut by_block = adapter.clone();
    by_block.targets[0].block = Some("std.linear".into());
    for (expected, words) in [
        (spec(1, 4.0, &["l1/weight", "l2/weight"]), "rank 2"),
        (spec(2, 8.0, &["l1/weight", "l2/weight"]), "alpha 4"),
        (spec(2, 4.0, &["l1/weight"]), "targets"),
        (
            spec(2, 4.0, &["l1/weight", "l2/weight", "emb/weight"]),
            "targets",
        ),
        (spec(2, 4.0, &["*/weight"]), "targets"),
        (by_block, "targets"),
    ] {
        let mut session = with_numbers(mlp(), &model);
        let error = session.load_adapter(checked(&path), &expected).unwrap_err();
        refused_with(&error, "EL-API-405", "EL-ENGINE-413");
        assert!(error.to_string().contains(words), "{error}");
        assert_eq!(session.parameter_count().unwrap().frozen, 0);
    }

    // The same targets in another order are the same adapter: it loads, and continues a
    // run that attached the adapter of the recipe anew.
    let recipe = spec(2, 4.0, &["l2/weight", "l1/weight"]);
    let mut attached = with_numbers(mlp(), &model);
    attached.adapt(&recipe).unwrap();
    train(attached.as_mut(), &mut Task::new(8), 2);
    let checkpoint = scratch.file("checkpoint");
    attached.save(&checkpoint).unwrap();
    let mut loaded = with_numbers(mlp(), &model);
    loaded.load_adapter(checked(&path), &recipe).unwrap();
    loaded.load(checked(&checkpoint)).unwrap();
    assert_eq!(loaded.steps_done(), 2);
}
