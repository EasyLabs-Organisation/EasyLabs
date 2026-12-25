//! What a checkpoint holds besides the weights is held to what the blocks of the session
//! keep: nothing missing, nothing foreign, the right element type, shape and sign, random
//! numbers only for blocks that draw them, and truth values that are 0 or 1.

mod common;

use common::{
    Scratch, Setup, Task, block_use, checked, mlp, node_after, noisy_setup, read, saved_bytes,
    train, with_edited_header,
};
use easylabs_api::{
    Block, BlockError, BlockFactory, BlockKind, BlockSpec, CheckCase, Comparison, ExampleInput,
    Forward, InputSpec, Layer, Ops, OutputSpec, ParamDecl, PortTypes, Tensors, port_type,
};
use easylabs_ir::{DType, Dim, ParamValue, PortRef, TensorType};
use serde_json::{Value, json};
use std::{collections::BTreeMap, fs};

/// Loads `bytes` into a fresh session of `setup`, requires a refusal whose message ends
/// with `code`, and returns the message.
fn refused(setup: &Setup, scratch: &Scratch, name: &str, bytes: &[u8], code: &str) -> String {
    let path = scratch.file(name);
    fs::write(&path, bytes).unwrap();
    let mut fresh = setup.cpu();
    let error = fresh.load(checked(&path)).unwrap_err();
    assert_eq!(error.code(), "EL-API-405", "{name}: {error}");
    let message = error.to_string();
    assert!(message.ends_with(&format!("({code})")), "{name}: {message}");
    assert_eq!(fresh.steps_done(), 0, "{name}");
    message
}

/// Loads `bytes` into a fresh session of `setup` and requires that to work.
fn accepted(setup: &Setup, scratch: &Scratch, name: &str, bytes: &[u8]) {
    let path = scratch.file(name);
    fs::write(&path, bytes).unwrap();
    setup.cpu().load(checked(&path)).unwrap();
}

/// The bytes of a checkpoint with the tensor `name` renamed to `new_name`.
fn renamed(bytes: &[u8], name: &str, new_name: &str) -> Vec<u8> {
    with_edited_header(bytes, |header, _| {
        let entry = header.as_object_mut().unwrap().remove(name).unwrap();
        header[new_name] = entry;
    })
}

/// The bytes of a checkpoint with another type and shape for the tensor `name`; the data
/// stays as it is.
fn retyped(bytes: &[u8], name: &str, dtype: &str, shape: &[usize]) -> Vec<u8> {
    with_edited_header(bytes, |header, _| {
        header[name]["dtype"] = json!(dtype);
        header[name]["shape"] = json!(shape);
    })
}

/// The bytes of a checkpoint with one more tensor, `name`, of `f32` values.
fn with_extra(bytes: &[u8], name: &str, shape: &[usize], values: &[f32]) -> Vec<u8> {
    let length = usize::try_from(u64::from_le_bytes(bytes[..8].try_into().unwrap())).unwrap();
    let end = bytes.len() - 8 - length;
    let data: Vec<u8> = values
        .iter()
        .flat_map(|value| value.to_le_bytes())
        .collect();
    let mut edited = with_edited_header(bytes, |header, _| {
        header[name] = json!({
            "dtype": "F32",
            "shape": shape,
            "data_offsets": [end, end + data.len()],
        });
    });
    edited.extend_from_slice(&data);
    edited
}

/// The bytes of a checkpoint whose header entry names `generators` as the generators.
fn with_generators(bytes: &[u8], generators: &Value) -> Vec<u8> {
    with_edited_header(bytes, |_, entry| {
        entry["generators"] = generators.clone();
    })
}

/// The bytes of a checkpoint with byte `place` of the data of tensor `name` set to `byte`.
fn with_byte(bytes: &[u8], name: &str, place: usize, byte: u8) -> Vec<u8> {
    let length = usize::try_from(u64::from_le_bytes(bytes[..8].try_into().unwrap())).unwrap();
    let header: Value = serde_json::from_slice(&bytes[8..8 + length]).unwrap();
    let start = usize::try_from(header[name]["data_offsets"][0].as_u64().unwrap()).unwrap();
    let mut changed = bytes.to_vec();
    changed[8 + length + start + place] = byte;
    changed
}

#[test]
fn a_moment_of_adamw_that_is_missing_or_foreign_is_refused() {
    let scratch = Scratch::new("moments");
    let setup = Setup::new(mlp()).with_adamw();
    let mut session = setup.cpu();
    train(session.as_mut(), &mut Task::new(setup.seed), 1);
    let good = saved_bytes(session.as_ref(), &scratch, "good");
    accepted(&setup, &scratch, "unchanged", &good);

    // The case: a moment under another name. Without the check the missing
    // running mean started again from zero.
    let lost = renamed(
        &good,
        "state:optimizer:mean/l1/weight",
        "state:optimizer:lost",
    );
    let message = refused(&setup, &scratch, "lost", &lost, "EL-ENGINE-023");
    assert!(message.contains("\"mean/l1/weight\""), "{message}");
    let moved = renamed(
        &good,
        "state:optimizer:square/out/bias",
        "state:node.out:square/out/bias",
    );
    let message = refused(&setup, &scratch, "moved", &moved, "EL-ENGINE-023");
    assert!(message.contains("\"square/out/bias\""), "{message}");

    // Everything is there, and one tensor more.
    for extra in [
        "state:optimizer:extra",
        "state:node.l1:extra",
        "state:node.ghost:extra",
        "state:schedule:extra",
        "state:loss:extra",
    ] {
        let bytes = with_extra(&good, extra, &[1], &[0.5]);
        let message = refused(&setup, &scratch, "extra", &bytes, "EL-ENGINE-022");
        let shown = extra.split_once(':').unwrap().1;
        let (block, key) = shown.split_once(':').unwrap();
        assert!(
            message.contains(&format!("\"{key}\" of {block}")),
            "{message}"
        );
    }

    // Before the first step AdamW keeps nothing.
    let unstarted = with_edited_header(&good, |_, entry| entry["steps_done"] = json!(0));
    refused(&setup, &scratch, "unstarted", &unstarted, "EL-ENGINE-022");
}

#[test]
fn a_moment_of_the_wrong_shape_type_or_sign_is_refused() {
    let scratch = Scratch::new("moment-values");
    let setup = Setup::new(mlp()).with_adamw();
    let mut session = setup.cpu();
    train(session.as_mut(), &mut Task::new(setup.seed), 2);
    let good = saved_bytes(session.as_ref(), &scratch, "good");
    let mean = "state:optimizer:mean/l1/weight";

    let flat = retyped(&good, mean, "F32", &[32 * 64]);
    let message = refused(&setup, &scratch, "flat", &flat, "EL-ENGINE-024");
    assert!(
        message.contains("[2048]") && message.contains("[32, 64]"),
        "{message}"
    );
    let whole = retyped(&good, mean, "I64", &[32 * 32]);
    let message = refused(&setup, &scratch, "whole", &whole, "EL-ENGINE-024");
    assert!(message.contains("i64"), "{message}");

    // A running mean of squares is never negative; the root of the next step would not be
    // a number.
    let square = "state:optimizer:square/l1/weight";
    let negative = (-1.0_f32).to_le_bytes();
    let mut bytes = good.clone();
    for (place, byte) in negative.into_iter().enumerate() {
        bytes = with_byte(&bytes, square, place, byte);
    }
    let message = refused(&setup, &scratch, "negative", &bytes, "EL-ENGINE-024");
    assert!(message.contains("negative"), "{message}");
    let zero = (-0.0_f32).to_le_bytes();
    let mut bytes = good.clone();
    for (place, byte) in zero.into_iter().enumerate() {
        bytes = with_byte(&bytes, square, place, byte);
    }
    accepted(&setup, &scratch, "zero", &bytes);
}

#[test]
fn sgd_keeps_a_velocity_per_tensor_only_with_momentum() {
    let scratch = Scratch::new("velocity");
    let mut setup = Setup::new(mlp());
    setup.optimizer = block_use("std.sgd", &[("momentum", ParamValue::Float(0.9))]);
    let mut session = setup.cpu();
    train(session.as_mut(), &mut Task::new(setup.seed), 1);
    let good = saved_bytes(session.as_ref(), &scratch, "good");
    accepted(&setup, &scratch, "unchanged", &good);
    let lost = renamed(
        &good,
        "state:optimizer:velocity/emb/weight",
        "state:optimizer:v",
    );
    let message = refused(&setup, &scratch, "lost", &lost, "EL-ENGINE-023");
    assert!(message.contains("\"velocity/emb/weight\""), "{message}");

    let plain = Setup::new(mlp());
    let mut session = plain.cpu();
    train(session.as_mut(), &mut Task::new(plain.seed), 1);
    let good = saved_bytes(session.as_ref(), &scratch, "plain");
    let ghost = with_extra(&good, "state:optimizer:velocity/l1/bias", &[64], &[0.0; 64]);
    refused(&plain, &scratch, "ghost", &ghost, "EL-ENGINE-022");
}

#[test]
fn random_numbers_are_taken_only_for_blocks_that_draw_them() {
    let scratch = Scratch::new("generators");
    let setup = Setup::new(mlp()).with_adamw();
    let mut session = setup.cpu();
    train(session.as_mut(), &mut Task::new(setup.seed), 1);
    let good = saved_bytes(session.as_ref(), &scratch, "good");
    for block in [
        "node.l1",
        "optimizer",
        "loss",
        "schedule",
        "ghost",
        "node.ghost",
    ] {
        let mut generators = serde_json::Map::new();
        generators.insert(block.to_owned(), json!(5));
        let bytes = with_generators(&good, &Value::Object(generators));
        let message = refused(&setup, &scratch, "generator", &bytes, "EL-ENGINE-025");
        assert!(message.contains(&format!("\"{block}\"")), "{message}");
    }

    // A block the engine does not know may draw random numbers, under its own name only.
    let noisy = noisy_setup().with_adamw();
    let mut session = noisy.cpu();
    train(session.as_mut(), &mut Task::new(noisy.seed), 1);
    let good = saved_bytes(session.as_ref(), &scratch, "noisy");
    accepted(&noisy, &scratch, "noisy-unchanged", &good);
    let bytes = with_edited_header(&good, |_, entry| {
        entry["generators"]["node.noise_c"] = json!(5);
    });
    refused(&noisy, &scratch, "noise-c", &bytes, "EL-ENGINE-025");
}

/// A layer that keeps, on every call, which of its inputs are positive.
struct Flag;

impl Layer for Flag {
    fn infer(&self, inputs: &PortTypes) -> Result<PortTypes, BlockError> {
        Ok(PortTypes::from([(
            "out".to_owned(),
            port_type(inputs, "x")?.clone(),
        )]))
    }

    fn declare_params(&self, _inputs: &PortTypes) -> Result<Vec<ParamDecl>, BlockError> {
        Ok(Vec::new())
    }

    fn forward(&mut self, ops: &mut dyn Ops, call: &Forward<'_>) -> Result<Tensors, BlockError> {
        let input = call.inputs.get("x")?;
        let zero = ops.scalar(0.0)?;
        let positive = ops.compare(Comparison::Greater, input, zero)?;
        ops.set_state("positive", positive)?;
        Ok(Tensors::one("out", input))
    }
}

fn flag_block() -> Block {
    let features = ExampleInput {
        tensor_type: TensorType {
            dtype: DType::F32,
            shape: vec![Dim::Fixed(2), Dim::Fixed(3)],
        },
        low: -1.0,
        high: 1.0,
    };
    Block {
        spec: BlockSpec {
            inputs: vec![InputSpec::wired("x", "Any features.")],
            outputs: vec![OutputSpec::new("out", "The same features.")],
            ..BlockSpec::native("test.flag", BlockKind::Layer, "Flag", "Keeps a flag.")
        },
        example: CheckCase {
            inputs: BTreeMap::from([("x".to_owned(), features)]),
            ..CheckCase::default()
        },
        factory: BlockFactory::layer(|_| Ok(Box::new(Flag))),
    }
}

#[test]
fn a_kept_truth_value_is_0_or_1() {
    let scratch = Scratch::new("truth");
    let mut graph = mlp();
    graph.nodes.push(node_after("flag", "test.flag", "l2", &[]));
    for node in &mut graph.nodes {
        if node.id.as_str() == "out" {
            node.inputs.insert(
                "x".to_owned(),
                PortRef {
                    node: "flag".into(),
                    port: "out".to_owned(),
                },
            );
        }
    }
    let mut setup = Setup::new(graph);
    setup.registry.register(flag_block()).unwrap();
    let mut session = setup.cpu();
    train(session.as_mut(), &mut Task::new(setup.seed), 1);
    let good = saved_bytes(session.as_ref(), &scratch, "good");
    let name = "state:node.flag:positive";
    for byte in [0, 1] {
        accepted(&setup, &scratch, "bit", &with_byte(&good, name, 3, byte));
    }
    for byte in [2, 255] {
        let bytes = with_byte(&good, name, 3, byte);
        let message = refused(&setup, &scratch, "byte", &bytes, "EL-ENGINE-007");
        assert!(message.contains("neither 0 nor 1"), "{message}");
    }
    assert_eq!(read(&scratch.file("good")), good);
}
