//! A checkpoint continues only the computation that wrote it: the same block code and the
//! same parameter defaults, not merely the same ids. And the bytes a session reads are the
//! bytes that were checked.

mod common;

use common::{Scratch, Setup, Task, checked, mlp, read, saved_bytes, train, with_edited_header};
use easylabs_api::{
    Block, BlockError, BlockFactory, BlockKind, BlockSpec, CheckCase, ExampleInput, Forward,
    InputSpec, Layer, Ops, OutputSpec, ParamDecl, ParamKind, ParamSpec, PortTypes, Session,
    Tensors, port_type,
};
use easylabs_ir::{DType, Dim, ParamValue, TensorType, fingerprint, verify_file};
use std::{collections::BTreeMap, fs};

/// The reference graph without attention with its activation replaced by `block`.
fn with_activation(block: Block) -> Setup {
    let mut setup = Setup::new(mlp());
    let id = block.spec.id.clone();
    setup.registry.register(block).unwrap();
    let act = setup
        .graph
        .nodes
        .iter_mut()
        .find(|node| node.id.as_str() == "act")
        .unwrap();
    act.block = id;
    setup
}

/// The activation written as the formula `source`, under the id `test.act`.
fn formula(source: &str) -> Setup {
    let limits = common::limits();
    let block = easylabs_formula::compile(source, BlockKind::Layer, &limits.formula)
        .unwrap()
        .into_block("test.act", "Act", "An activation under test.");
    with_activation(block)
}

/// Requires `fresh` to refuse the checkpoint at `path` as one of another request.
fn refused_as_other(fresh: &mut dyn Session, path: &std::path::Path) {
    let error = fresh.load(checked(path)).unwrap_err();
    assert_eq!(error.code(), "EL-API-405", "{error}");
    assert!(error.to_string().ends_with("(EL-ENGINE-013)"), "{error}");
    assert_eq!(fresh.steps_done(), 0);
}

#[test]
fn a_checkpoint_of_other_block_code_under_the_same_id_is_refused() {
    let scratch = Scratch::new("other-code");
    let batch = Task::new(4).next_batch();
    let original = formula("x");
    let mut session = original.cpu();
    session.train_step(&batch).unwrap();
    let path = scratch.file("x");
    session.save(&path).unwrap();

    // The case: the same id and graph, the formula -x instead of x.
    let mut negated = formula("-x").cpu();
    refused_as_other(negated.as_mut(), &path);
    // The same code continues.
    let mut same = formula("x").cpu();
    same.load(checked(&path)).unwrap();
    assert_eq!(same.eval(&batch).unwrap(), session.eval(&batch).unwrap());
}

/// A layer that multiplies its input by the parameter `factor`.
struct Scale {
    factor: f32,
}

impl Layer for Scale {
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
        Ok(Tensors::one("out", ops.mul_scalar(input, self.factor)?))
    }
}

/// The scaling layer `test.scale` whose factor defaults to `default`.
fn scale(default: f64) -> Block {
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
            params: vec![ParamSpec::optional(
                "factor",
                ParamKind::Float,
                ParamValue::Float(default),
                "What the input is multiplied by.",
            )],
            inputs: vec![InputSpec::wired("x", "Any features.")],
            outputs: vec![OutputSpec::new("out", "The features, scaled.")],
            ..BlockSpec::native("test.scale", BlockKind::Layer, "Scale", "Scales.")
        },
        example: CheckCase {
            inputs: BTreeMap::from([("x".to_owned(), features)]),
            ..CheckCase::default()
        },
        factory: BlockFactory::layer(|params| {
            Ok(Box::new(Scale {
                factor: params.float("factor")? as f32,
            }))
        }),
    }
}

#[test]
fn a_checkpoint_of_a_block_with_other_parameter_defaults_is_refused() {
    let scratch = Scratch::new("other-default");
    let original = with_activation(scale(1.0));
    let mut session = original.cpu();
    train(session.as_mut(), &mut Task::new(original.seed), 1);
    let path = scratch.file("one");
    session.save(&path).unwrap();
    let mut doubled = with_activation(scale(2.0)).cpu();
    refused_as_other(doubled.as_mut(), &path);
    with_activation(scale(1.0))
        .cpu()
        .load(checked(&path))
        .unwrap();
}

#[test]
fn only_the_bytes_recorded_for_a_checkpoint_reach_a_session() {
    // The case: the entries of two weights of the same shape swapped in the
    // header of the file. The file is still well formed; what refuses it is the checksum
    // recorded when it was written.
    let scratch = Scratch::new("swapped");
    let setup = Setup::new(mlp()).with_adamw();
    let mut session = setup.cpu();
    train(session.as_mut(), &mut Task::new(setup.seed), 1);
    let good = saved_bytes(session.as_ref(), &scratch, "good");
    let recorded = fingerprint(&good);
    let swapped = with_edited_header(&good, |header, _| {
        let first = header["emb/weight"].clone();
        header["emb/weight"] = header["out/weight"].clone();
        header["out/weight"] = first;
    });
    let path = scratch.file("swapped");
    fs::write(&path, &swapped).unwrap();
    assert!(verify_file(&path, &recorded, None, u64::MAX).is_err());
    let unchanged = verify_file(&scratch.file("good"), &recorded, None, u64::MAX).unwrap();
    setup.cpu().load(unchanged).unwrap();
    assert_eq!(read(&scratch.file("good")), good);
}

/// On systems where a checked file can still be written to, the session hashes the bytes
/// it read and refuses them if they are not the bytes that were checked.
#[cfg(not(windows))]
#[test]
fn a_checkpoint_changed_after_its_check_is_refused() {
    use std::io::{Seek, SeekFrom, Write};
    let scratch = Scratch::new("changed");
    let setup = Setup::new(mlp());
    let mut session = setup.cpu();
    train(session.as_mut(), &mut Task::new(setup.seed), 1);
    let good = saved_bytes(session.as_ref(), &scratch, "good");
    let path = scratch.file("good");
    let verified = verify_file(&path, &fingerprint(&good), None, u64::MAX).unwrap();
    let mut writer = fs::OpenOptions::new().write(true).open(&path).unwrap();
    writer.seek(SeekFrom::End(-1)).unwrap();
    writer.write_all(&[good[good.len() - 1] ^ 1]).unwrap();
    drop(writer);
    let mut fresh = setup.cpu();
    let error = fresh.load(verified).unwrap_err();
    assert!(error.to_string().ends_with("(EL-ENGINE-026)"), "{error}");
}

#[test]
fn a_checkpoint_of_another_request_is_refused_from_its_header_before_its_tensors() {
    let scratch = Scratch::new("header-first");
    let setup = Setup::new(mlp());
    let mut writer = setup.cpu();
    train(writer.as_mut(), &mut Task::new(3), 1);
    let whole = saved_bytes(writer.as_ref(), &scratch, "whole");
    // One tensor declared as bytes instead of 32-bit numbers: the header is whole, but
    // that tensor cannot be decoded.
    let broken = with_edited_header(&whole, |header, _| {
        let entry = &mut header["emb/weight"];
        entry["dtype"] = serde_json::json!("U8");
        let mut shape = entry["shape"].as_array().unwrap().clone();
        shape.push(serde_json::json!(4));
        entry["shape"] = serde_json::Value::Array(shape);
    });
    let path = scratch.file("broken");
    fs::write(&path, &broken).unwrap();

    // The session it belongs to decodes the tensors and finds the broken one.
    let error = setup.cpu().load(checked(&path)).unwrap_err();
    assert!(error.to_string().contains("emb/weight"), "{error}");
    // A session of another request, of another length or one that the checkpoint has
    // run past refuses it from the header, before a tensor is decoded.
    let other_seed = Setup {
        seed: setup.seed + 1,
        ..Setup::new(mlp())
    };
    let error = other_seed.cpu().load(checked(&path)).unwrap_err();
    assert!(error.to_string().ends_with("(EL-ENGINE-013)"), "{error}");
    let other_length = Setup {
        total_steps: setup.total_steps + 1,
        ..Setup::new(mlp())
    };
    let error = other_length.cpu().load(checked(&path)).unwrap_err();
    assert!(!error.to_string().contains("emb/weight"), "{error}");
    assert!(error.to_string().contains("steps"), "{error}");
}
