//! A tensor that cannot be laid out in memory, or that would take more memory than a
//! tensor may, is refused with an error before anything is reserved for it. Nothing
//! panics, and the session stays as it was.

mod common;

use common::{Setup, tensor_ops::engine_ops};
use easylabs_api::{Batch, Binary, Comparison, Distribution, HostTensor, OpsError, TARGET};
use easylabs_engine::BurnEngine;
use easylabs_ir::{DType, DeviceChoice, Graph};
use serde_json::json;
use std::panic::{AssertUnwindSafe, catch_unwind};

/// Runs `compute` and requires an error: neither a result nor a panic.
fn refused<T: std::fmt::Debug>(
    label: &str,
    compute: impl FnOnce() -> Result<T, OpsError>,
) -> OpsError {
    match catch_unwind(AssertUnwindSafe(compute)) {
        Ok(Err(error)) => error,
        Ok(Ok(found)) => panic!("{label}: a result came back: {found:?}"),
        Err(_) => panic!("{label}: the operation panicked"),
    }
}

#[test]
fn a_shape_that_cannot_be_laid_out_in_memory_is_refused_without_a_panic() {
    let mut ops = engine_ops(0);
    let uniform = Distribution::Uniform {
        low: 0.0,
        high: 1.0,
    };
    // Each of these counts fits a `usize`, but its bytes do not fit the memory a program
    // can address.
    for shape in [vec![usize::MAX], vec![1 << 62], vec![1 << 31, 1 << 31]] {
        let error = refused("random", || ops.random(uniform, &shape));
        assert!(error.to_string().contains("memory"), "{shape:?}: {error}");
        let error = refused("full", || ops.full(&shape, 1.0));
        assert!(error.to_string().contains("memory"), "{shape:?}: {error}");
    }
}

/// A graph whose attention compares every one of `context` positions with every other:
/// a few trainable numbers, but a matrix of scores with `context` squared elements.
fn long_attention(context: usize) -> Graph {
    Graph::from_value(json!({
        "schema_version": 1,
        "name": "long-attention",
        "nodes": [
            { "id": "ids", "block": "std.input_ids",
              "params": { "vocab": 2, "context": context } },
            { "id": "emb", "block": "std.embedding",
              "inputs": { "x": { "node": "ids", "port": "out" } },
              "params": { "vocab": 2, "width": 1 } },
            { "id": "attn", "block": "std.attention",
              "inputs": { "x": { "node": "emb", "port": "out" } },
              "params": { "heads": 1 } },
            { "id": "out", "block": "std.head",
              "inputs": { "x": { "node": "attn", "port": "out" } },
              "params": { "vocab": 2 } }
        ],
        "outputs": [ { "node": "out", "port": "out" } ]
    }))
    .unwrap()
}

/// One sequence of `length` zeros, with zeros as targets.
fn zeros(length: usize) -> Batch {
    let tensor = || HostTensor::i64(vec![1, length], vec![0; length]).unwrap();
    Batch::from([("ids".to_owned(), tensor()), (TARGET.to_owned(), tensor())])
}

#[test]
fn a_step_whose_attention_scores_exceed_the_memory_of_the_worker_is_refused() {
    // 4096 positions: the scores take 64 MiB, the worker has 16 MiB.
    let mut setup = Setup::new(long_attention(4_096));
    setup.limits.worker.memory_mib = 16;
    let mut session = setup.cpu();
    let error = session.train_step(&zeros(4_096)).unwrap_err();
    assert_eq!(error.code(), "EL-API-403", "{error}");
    let message = error.to_string();
    assert!(message.contains("node \"attn\""), "{message}");
    assert!(message.contains("bytes"), "{message}");
    assert_eq!(session.steps_done(), 0);
    // A shorter sequence fits and trains.
    session.train_step(&zeros(64)).unwrap();

    // The case: 65536 positions would need 16 GiB for the scores alone, in
    // a worker of 1 GiB. Nothing of that is reserved.
    let mut setup = Setup::new(long_attention(65_536));
    setup.limits.worker.memory_mib = 1_024;
    let mut session = setup.cpu();
    let error = session.train_step(&zeros(65_536)).unwrap_err();
    assert_eq!(error.code(), "EL-API-403", "{error}");
    assert_eq!(session.steps_done(), 0);
}

#[test]
fn every_operation_that_makes_a_larger_tensor_keeps_to_the_limit_of_the_caller() {
    let mut ops = BurnEngine::new()
        .with_tensor_limit(1 << 20)
        .ops(DeviceChoice::Cpu, 0)
        .unwrap();
    let ops = ops.as_mut();
    let over = |error: OpsError| {
        let message = error.to_string();
        assert!(message.contains("1048576 bytes"), "{message}");
    };
    // 512 x 512 numbers of four bytes take exactly the limit; one column more does not fit.
    ops.full(&[512, 512], 1.0).unwrap();
    over(refused("full", || ops.full(&[512, 513], 1.0)));
    let uniform = Distribution::Uniform {
        low: 0.0,
        high: 1.0,
    };
    over(refused("random", || ops.random(uniform, &[512, 513])));
    let values = vec![0.0; 512 * 513];
    over(refused("tensor_f32", || {
        ops.tensor_f32(&[512, 513], &values)
    }));

    // Small operands whose result grows past the limit.
    let column = ops.full(&[2048, 1], 1.0).unwrap();
    let row = ops.full(&[1, 2048], 1.0).unwrap();
    over(refused("add", || ops.binary(Binary::Add, column, row)));
    over(refused("compare", || {
        ops.compare(Comparison::Greater, column, row)
    }));
    let condition = ops.compare(Comparison::Equal, column, column).unwrap();
    over(refused("where", || ops.where_(condition, column, row)));
    over(refused("matmul", || ops.matmul(column, row)));
    let table = ops.full(&[4, 1024], 1.0).unwrap();
    let indices = ops.tensor_i64(&[300], &[0; 300]).unwrap();
    over(refused("select", || ops.select(table, 0, indices)));
    // A truth value takes one byte, a whole number eight.
    let short = ops.full(&[1024, 1], 1.0).unwrap();
    let wide = ops.full(&[1, 1024], 1.0).unwrap();
    let truth = ops.compare(Comparison::Greater, short, wide).unwrap();
    over(refused("cast", || ops.cast(truth, DType::I64)));

    // The operations stay usable.
    let small = ops.binary(Binary::Add, short, short).unwrap();
    assert_eq!(ops.shape(small).unwrap(), vec![1024, 1]);
}
