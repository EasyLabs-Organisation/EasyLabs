//! A small fixed measure of speed on the processor, left out of ordinary runs:
//!
//! ```text
//! cargo test -p easylabs-engine --test speed -- --ignored --nocapture --test-threads=1
//! ```
//!
//! Each workload runs once to warm up and then `ROUNDS` times; a line gives the median and
//! the range in milliseconds.
//!
//! - A chain of element-wise operations with its gradient, on 32 and on 2 048 elements:
//!   `log(sqrt((exp(x) * x) / exp(x)))` at `x = 0.5`, summed, derived with respect to `x`
//!   and read back, `CHAIN_REPEATS` times with fresh operations.
//! - `STEPS` training steps of a small MLP: embedding, two linear layers, head.
//! - `STEPS` training steps of one transformer block: layer norm, attention, RMS norm,
//!   feed-forward, head.
//!
//! It uses only what every version of the engine offers, so that two versions can be
//! measured on the same machine one after the other.

use easylabs_api::{
    Batch, CompileRequest, Engine, Generator, HostTensor, PortTypes, Session, TARGET,
};
use easylabs_engine::{BurnEngine, standard_registry};
use easylabs_ir::{
    BlockUse, DType, DeviceChoice, Dim, Graph, Hardware, ParamValue, SafetyProfile, TensorType,
};
use std::time::Instant;

/// The measured runs of a workload, after one to warm up.
const ROUNDS: usize = 11;
/// How often one run computes the chain.
const CHAIN_REPEATS: usize = 120;
/// The training steps of one run.
const STEPS: usize = 20;
/// The task of the graphs: continue the sequence `(start + i) mod VOCAB`.
const VOCAB: usize = 32;
const CONTEXT: usize = 16;
const BATCH: usize = 8;

/// Runs `work` once, then `ROUNDS` times, and prints the median and the range.
fn measure(label: &str, mut work: impl FnMut()) {
    work();
    let mut times: Vec<f64> = (0..ROUNDS)
        .map(|_| {
            let start = Instant::now();
            work();
            start.elapsed().as_secs_f64() * 1e3
        })
        .collect();
    times.sort_by(f64::total_cmp);
    println!(
        "speed | {label} | median {:.1} ms | range {:.1} to {:.1} ms",
        times[ROUNDS / 2],
        times[0],
        times[ROUNDS - 1]
    );
}

/// The chain on `elements` elements, `CHAIN_REPEATS` times with fresh operations.
fn chain(elements: usize) {
    for _ in 0..CHAIN_REPEATS {
        let mut ops = BurnEngine::new().ops(DeviceChoice::Cpu, 0).unwrap();
        let start = ops.full(&[elements], 0.5).unwrap();
        let x = ops.watch(start).unwrap();
        let grown = ops.exp(x).unwrap();
        let product = ops.mul(grown, x).unwrap();
        let quotient = ops.div(product, grown).unwrap();
        let root = ops.sqrt(quotient).unwrap();
        let logarithm = ops.log(root).unwrap();
        let total = ops.sum(logarithm).unwrap();
        let gradient = ops.gradients(total, &[x]).unwrap()[0];
        let values = ops.read(gradient).unwrap();
        // d/dx log(sqrt(x)) = 1 / (2x) = 1 at 0.5.
        assert!(values.iter().all(|value| (value - 1.0).abs() < 1e-5));
    }
}

/// The use of a block with these parameters.
fn block_use(id: &str, params: &[(&str, ParamValue)]) -> BlockUse {
    BlockUse {
        id: id.into(),
        params: params
            .iter()
            .map(|(name, value)| ((*name).to_owned(), value.clone()))
            .collect(),
    }
}

/// A session of `graph` on the processor: cross entropy, plain SGD at 0.5, seed 17.
fn session(graph: &[u8]) -> Box<dyn Session> {
    let graph = Graph::from_json(graph).unwrap();
    let registry = standard_registry().unwrap();
    let limits = SafetyProfile::Standard.limits(&Hardware { memory_mib: 16_384 });
    let named = |name: &str| Dim::Symbol(name.to_owned());
    let tokens = TensorType {
        dtype: DType::I64,
        shape: vec![named("batch"), named("seq")],
    };
    let batch = PortTypes::from([
        ("ids".to_owned(), tokens.clone()),
        (TARGET.to_owned(), tokens),
    ]);
    BurnEngine::new()
        .compile(&CompileRequest {
            graph: &graph,
            registry: &registry,
            limits: &limits,
            batch: &batch,
            loss: &block_use("std.cross_entropy", &[]),
            optimizer: &block_use("std.sgd", &[]),
            schedule: &block_use("std.constant", &[("lr", ParamValue::Float(0.5))]),
            total_steps: ((ROUNDS + 1) * STEPS) as u64,
            device: DeviceChoice::Cpu,
            seed: 17,
        })
        .unwrap()
}

/// The batches of the task, from a generator of their own.
fn batches(count: usize) -> Vec<Batch> {
    let mut generator = Generator::for_name(5, "batches");
    (0..count)
        .map(|_| {
            let mut ids = Vec::with_capacity(BATCH * CONTEXT);
            let mut targets = Vec::with_capacity(BATCH * CONTEXT);
            for _ in 0..BATCH {
                let start = (generator.next_u64() % VOCAB as u64) as usize;
                for position in 0..CONTEXT {
                    ids.push(((start + position) % VOCAB) as i64);
                    targets.push(((start + position + 1) % VOCAB) as i64);
                }
            }
            let shape = vec![BATCH, CONTEXT];
            Batch::from([
                (
                    "ids".to_owned(),
                    HostTensor::i64(shape.clone(), ids).unwrap(),
                ),
                (TARGET.to_owned(), HostTensor::i64(shape, targets).unwrap()),
            ])
        })
        .collect()
}

/// `STEPS` steps of one session of `graph` per run.
fn steps(label: &str, graph: &[u8]) {
    let batches = batches(STEPS);
    let mut session = session(graph);
    measure(label, || {
        for batch in &batches {
            let report = session.train_step(batch).unwrap();
            assert!(report.loss.is_finite());
        }
    });
}

#[test]
#[ignore = "a measure of speed, run on its own"]
fn speed_of_small_workloads_on_the_processor() {
    measure("chain with gradient, 32 elements", || chain(32));
    measure("chain with gradient, 2048 elements", || chain(2048));
    steps("MLP, 20 training steps", include_bytes!("data/mlp.json"));
    steps(
        "transformer block, 20 training steps",
        include_bytes!("data/transformer_block.json"),
    );
}
