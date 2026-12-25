//! Measures how long the reference transformer block takes for 200 training steps, on the
//! processor and, if the machine has a usable one, on the graphics card.
//!
//! ```text
//! cargo run --release --example measure -p easylabs-engine
//! ```
//!
//! Every device is measured three times with a fresh session. The time of a run includes
//! its first step, in which a graphics card also prepares its programs; that step is shown
//! on its own as well.

use easylabs_api::{Batch, CompileRequest, Engine, Generator, HostTensor, PortTypes, TARGET};
use easylabs_engine::{BurnEngine, standard_registry};
use easylabs_ir::{
    BlockUse, DType, DeviceChoice, Dim, Graph, Hardware, ParamValue, SafetyProfile, TensorType,
};
use std::{error::Error, time::Instant};

/// The task of the reference graph: continue the sequence `(start + i) mod VOCAB`.
const VOCAB: usize = 32;
const CONTEXT: usize = 16;
const BATCH: usize = 8;
const STEPS: u64 = 200;
const ROUNDS: usize = 3;
const SEED: u64 = 17;

fn block_use(id: &str, params: &[(&str, ParamValue)]) -> BlockUse {
    BlockUse {
        id: id.into(),
        params: params
            .iter()
            .map(|(name, value)| ((*name).to_owned(), value.clone()))
            .collect(),
    }
}

/// The next batch of the task: token ids and, per position, the id that follows.
fn next_batch(generator: &mut Generator) -> Result<Batch, Box<dyn Error>> {
    let mut ids = Vec::with_capacity(BATCH * CONTEXT);
    let mut targets = Vec::with_capacity(BATCH * CONTEXT);
    for _ in 0..BATCH {
        let start = usize::try_from(generator.next_u64() % VOCAB as u64)?;
        for position in 0..CONTEXT {
            ids.push(i64::try_from((start + position) % VOCAB)?);
            targets.push(i64::try_from((start + position + 1) % VOCAB)?);
        }
    }
    let shape = vec![BATCH, CONTEXT];
    Ok(Batch::from([
        ("ids".to_owned(), HostTensor::i64(shape.clone(), ids)?),
        (TARGET.to_owned(), HostTensor::i64(shape, targets)?),
    ]))
}

fn main() -> Result<(), Box<dyn Error>> {
    let graph = Graph::from_json(include_bytes!("../tests/data/transformer_block.json"))?;
    let registry = standard_registry()?;
    let limits = SafetyProfile::Standard.limits(&Hardware { memory_mib: 16_384 });
    let tokens = TensorType {
        dtype: DType::I64,
        shape: vec![
            Dim::Symbol("batch".to_owned()),
            Dim::Symbol("seq".to_owned()),
        ],
    };
    let batch = PortTypes::from([
        ("ids".to_owned(), tokens.clone()),
        (TARGET.to_owned(), tokens),
    ]);
    let loss = block_use("std.cross_entropy", &[]);
    let optimizer = block_use("std.adamw", &[]);
    let schedule = block_use(
        "std.cosine",
        &[
            ("lr", ParamValue::Float(0.01)),
            ("warmup", ParamValue::Int(3)),
        ],
    );
    let engine = BurnEngine::new();
    for info in engine.devices() {
        println!("device: {}", info.name);
    }

    for (device, name) in [(DeviceChoice::Cpu, "cpu"), (DeviceChoice::Gpu, "gpu")] {
        for round in 1..=ROUNDS {
            let request = CompileRequest {
                graph: &graph,
                registry: &registry,
                limits: &limits,
                batch: &batch,
                loss: &loss,
                optimizer: &optimizer,
                schedule: &schedule,
                total_steps: STEPS,
                device,
                seed: SEED,
            };
            let mut session = match engine.compile(&request) {
                Ok(session) => session,
                Err(error) if error.can_fall_back_to_cpu() => {
                    println!("{name}: not measured, {error}");
                    break;
                }
                Err(error) => return Err(error.into()),
            };
            let mut batches = Generator::for_name(SEED, "batches");
            let started = Instant::now();
            let mut first_step = None;
            let mut losses = (0.0, 0.0);
            for step in 0..STEPS {
                let report = session.train_step(&next_batch(&mut batches)?)?;
                if step == 0 {
                    first_step = Some(started.elapsed());
                    losses.0 = report.loss;
                }
                losses.1 = report.loss;
            }
            let total = started.elapsed();
            let first_step = first_step.unwrap_or_default();
            println!(
                "{name} round {round}: {STEPS} steps in {:.3} s (first step {:.3} s, the other \
                 {} steps {:.3} s), loss {:.4} -> {:.4}",
                total.as_secs_f64(),
                first_step.as_secs_f64(),
                STEPS - 1,
                (total - first_step).as_secs_f64(),
                losses.0,
                losses.1
            );
        }
    }
    Ok(())
}
