//! Helpers shared by the integration tests.
#![allow(dead_code)]

pub mod block_runs;
pub mod features;
pub mod llama_reference;
pub mod llama_small;
pub mod lora;
pub mod moe_task;
pub mod preference;
pub mod runner;
pub mod tensor_ops;

use easylabs_api::{
    Batch, CompileRequest, Engine, EngineError, Generator, HostTensor, PortTypes, Registry,
    Session, StepReport, TARGET,
};
use easylabs_engine::{BurnEngine, standard_registry};
use easylabs_ir::{
    BlockUse, DType, DeviceChoice, Dim, Graph, Hardware, Limits, Node, ParamValue, PortRef,
    SafetyProfile, TensorType, VerifiedFile, fingerprint, verify_file,
};
use std::{
    collections::BTreeMap,
    fs,
    io::Write,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU32, Ordering},
};

/// Writes `line` to the terminal at once. What a test prints is kept until it ends, and shown
/// only if it fails; a test that takes minutes says this way that it goes on.
pub fn say(line: &str) {
    // A closed terminal is no fault of the test.
    let _ = std::io::stderr().write_all(format!("{line}\n").as_bytes());
}

/// The task of the reference graphs: continue the sequence `(start + i) mod VOCAB`.
pub const VOCAB: usize = 32;
/// The length of a sequence of the task.
pub const CONTEXT: usize = 16;
/// The number of sequences in a batch of the task.
pub const BATCH: usize = 8;

/// The limits of the standard profile on a machine with 16 GiB of memory.
pub fn limits() -> Limits {
    SafetyProfile::Standard.limits(&Hardware { memory_mib: 16_384 })
}

/// The reference graph without attention: embedding, two linear layers, head.
pub fn mlp() -> Graph {
    Graph::from_json(include_bytes!("../data/mlp.json")).unwrap()
}

/// The reference graph with one transformer block.
pub fn transformer_block() -> Graph {
    Graph::from_json(include_bytes!("../data/transformer_block.json")).unwrap()
}

/// A named length.
pub fn named(name: &str) -> Dim {
    Dim::Symbol(name.to_owned())
}

/// The type of token ids `[batch, seq]`.
pub fn token_type() -> TensorType {
    TensorType {
        dtype: DType::I64,
        shape: vec![named("batch"), named("seq")],
    }
}

/// The fields of a batch of the task: token ids and, per position, the id that follows.
pub fn token_batch_types() -> PortTypes {
    PortTypes::from([
        ("ids".to_owned(), token_type()),
        (TARGET.to_owned(), token_type()),
    ])
}

/// The use of a block with these parameters.
pub fn block_use(id: &str, params: &[(&str, ParamValue)]) -> BlockUse {
    BlockUse {
        id: id.into(),
        params: params
            .iter()
            .map(|(name, value)| ((*name).to_owned(), value.clone()))
            .collect(),
    }
}

/// The batches of the task, drawn from a generator of their own.
pub struct Task {
    generator: Generator,
}

impl Task {
    /// The stream of batches for `seed`.
    pub fn new(seed: u64) -> Self {
        Self {
            generator: Generator::for_name(seed, "batches"),
        }
    }

    /// The token ids and the targets of the next batch, row by row.
    pub fn next_rows(&mut self) -> (Vec<i64>, Vec<i64>) {
        let mut ids = Vec::with_capacity(BATCH * CONTEXT);
        let mut targets = Vec::with_capacity(BATCH * CONTEXT);
        for _ in 0..BATCH {
            let start = (self.generator.next_u64() % VOCAB as u64) as usize;
            for position in 0..CONTEXT {
                ids.push(((start + position) % VOCAB) as i64);
                targets.push(((start + position + 1) % VOCAB) as i64);
            }
        }
        (ids, targets)
    }

    /// The next batch, with token ids as targets.
    pub fn next_batch(&mut self) -> Batch {
        let (ids, targets) = self.next_rows();
        let shape = vec![BATCH, CONTEXT];
        Batch::from([
            (
                "ids".to_owned(),
                HostTensor::i64(shape.clone(), ids).unwrap(),
            ),
            (TARGET.to_owned(), HostTensor::i64(shape, targets).unwrap()),
        ])
    }
}

/// Everything a session is prepared from, with the defaults of the tests: the standard
/// registry, cross entropy, plain SGD with a constant learning rate of 0.5, seed 17.
pub struct Setup {
    pub graph: Graph,
    pub registry: Registry,
    pub limits: Limits,
    pub batch: PortTypes,
    pub loss: BlockUse,
    pub optimizer: BlockUse,
    pub schedule: BlockUse,
    pub total_steps: u64,
    pub seed: u64,
    pub engine: BurnEngine,
}

impl Setup {
    /// The defaults for `graph`.
    pub fn new(graph: Graph) -> Self {
        Self {
            graph,
            registry: standard_registry().unwrap(),
            limits: limits(),
            batch: token_batch_types(),
            loss: block_use("std.cross_entropy", &[]),
            optimizer: block_use("std.sgd", &[]),
            schedule: block_use("std.constant", &[("lr", ParamValue::Float(0.5))]),
            total_steps: 50,
            seed: 17,
            engine: BurnEngine::new(),
        }
    }

    /// The same with AdamW and a cosine schedule with warm-up: a recipe whose optimizer
    /// and schedule both depend on what happened before.
    pub fn with_adamw(mut self) -> Self {
        self.optimizer = block_use("std.adamw", &[]);
        self.schedule = block_use(
            "std.cosine",
            &[
                ("lr", ParamValue::Float(0.01)),
                ("warmup", ParamValue::Int(3)),
            ],
        );
        self
    }

    /// Prepares a session on `device`.
    pub fn compile(&self, device: DeviceChoice) -> Result<Box<dyn Session>, EngineError> {
        self.engine.compile(&CompileRequest {
            graph: &self.graph,
            registry: &self.registry,
            limits: &self.limits,
            batch: &self.batch,
            loss: &self.loss,
            optimizer: &self.optimizer,
            schedule: &self.schedule,
            total_steps: self.total_steps,
            device,
            seed: self.seed,
        })
    }

    /// Prepares a session on the processor.
    pub fn cpu(&self) -> Box<dyn Session> {
        self.compile(DeviceChoice::Cpu).unwrap()
    }
}

/// Trains `session` for `steps` steps on the task and returns the report of every step.
pub fn train(session: &mut dyn Session, task: &mut Task, steps: usize) -> Vec<StepReport> {
    (0..steps)
        .map(|_| session.train_step(&task.next_batch()).unwrap())
        .collect()
}

/// The bits of the loss of every step: two runs agree exactly if these agree.
pub fn loss_bits(reports: &[StepReport]) -> Vec<u32> {
    reports.iter().map(|report| report.loss.to_bits()).collect()
}

/// A fresh, empty folder for one test; it is removed when the value is dropped.
pub struct Scratch {
    folder: PathBuf,
}

impl Scratch {
    /// A folder for the test called `test`.
    pub fn new(test: &str) -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let folder = std::env::temp_dir().join(format!(
            "easylabs-engine-{test}-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&folder).unwrap();
        Self { folder }
    }

    /// The path of the file called `name` in the folder.
    pub fn file(&self, name: &str) -> PathBuf {
        self.folder.join(name)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.folder);
    }
}

/// Saves the session into `scratch` under `name` and returns the bytes of the file: the
/// exact state of the model, its optimizer and its random numbers.
pub fn saved_bytes(session: &dyn Session, scratch: &Scratch, name: &str) -> Vec<u8> {
    let path = scratch.file(name);
    session.save(&path).unwrap();
    read(&path)
}

/// The bytes of a file.
pub fn read(path: &Path) -> Vec<u8> {
    fs::read(path).unwrap()
}

/// The checkpoint file at `path`, checked against the checksum of its bytes as they are
/// now: what the event log of a run hands to a session.
pub fn checked(path: &Path) -> VerifiedFile {
    verify_file(path, &fingerprint(&read(path)), None, u64::MAX).unwrap()
}

/// The bytes of a checkpoint whose header `change` has edited: the safetensors header
/// (tensor entries by name) and the entry of EasyLabs within it. The data stays as it is.
pub fn with_edited_header(
    bytes: &[u8],
    change: impl FnOnce(&mut serde_json::Value, &mut serde_json::Value),
) -> Vec<u8> {
    let length = usize::try_from(u64::from_le_bytes(bytes[..8].try_into().unwrap())).unwrap();
    let end = 8 + length;
    let mut header: serde_json::Value = serde_json::from_slice(&bytes[8..end]).unwrap();
    let mut entry: serde_json::Value =
        serde_json::from_str(header["__metadata__"]["easylabs"].as_str().unwrap()).unwrap();
    change(&mut header, &mut entry);
    header["__metadata__"]["easylabs"] = serde_json::Value::String(entry.to_string());
    let mut text = serde_json::to_vec(&header).unwrap();
    while !text.len().is_multiple_of(8) {
        text.push(b' ');
    }
    let length = u64::try_from(text.len()).unwrap().to_le_bytes();
    [length.as_slice(), &text, &bytes[end..]].concat()
}

/// Parameter values by name.
pub fn values(pairs: &[(&str, ParamValue)]) -> BTreeMap<String, ParamValue> {
    pairs
        .iter()
        .map(|(name, value)| ((*name).to_owned(), value.clone()))
        .collect()
}

/// A layer for tests that draws random numbers and keeps state: on every call it counts
/// the call in a kept tensor and draws noise, which it adds to its input while training.
pub mod noise {
    use easylabs_api::{
        Block, BlockError, BlockFactory, BlockKind, BlockSpec, CheckCase, Distribution,
        ExampleInput, Forward, InputSpec, Layer, Ops, OutputSpec, ParamDecl, PortTypes, Tensors,
        port_type,
    };
    use easylabs_ir::{DType, Dim, TensorType};
    use std::collections::BTreeMap;

    /// The id of the block.
    pub const ID: &str = "test.noise";

    struct Noise;

    impl Layer for Noise {
        fn infer(&self, inputs: &PortTypes) -> Result<PortTypes, BlockError> {
            Ok(PortTypes::from([(
                "out".to_owned(),
                port_type(inputs, "x")?.clone(),
            )]))
        }

        fn declare_params(&self, _inputs: &PortTypes) -> Result<Vec<ParamDecl>, BlockError> {
            Ok(Vec::new())
        }

        fn forward(
            &mut self,
            ops: &mut dyn Ops,
            call: &Forward<'_>,
        ) -> Result<Tensors, BlockError> {
            let input = call.inputs.get("x")?;
            let calls = match ops.state("calls")? {
                Some(calls) => ops.add_scalar(calls, 1.0)?,
                None => ops.scalar(1.0)?,
            };
            ops.set_state("calls", calls)?;
            let shape = ops.shape(input)?;
            let noise = ops.random(
                Distribution::Normal {
                    mean: 0.0,
                    deviation: 0.05,
                },
                &shape,
            )?;
            if !call.training {
                return Ok(Tensors::one("out", input));
            }
            Ok(Tensors::one("out", ops.add(input, noise)?))
        }
    }

    /// The block, for a registry.
    pub fn block() -> Block {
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
                outputs: vec![OutputSpec::new("out", "The features with noise added.")],
                ..BlockSpec::native(ID, BlockKind::Layer, "Noise", "Adds random noise.")
            },
            example: CheckCase {
                inputs: BTreeMap::from([("x".to_owned(), features)]),
                ..CheckCase::default()
            },
            factory: BlockFactory::layer(|_| Ok(Box::new(Noise))),
        }
    }
}

/// A node that reads the output `out` of the node `from` as its input `x`.
pub fn node_after(id: &str, block: &str, from: &str, params: &[(&str, ParamValue)]) -> Node {
    Node {
        id: id.into(),
        block: block.into(),
        inputs: BTreeMap::from([(
            "x".to_owned(),
            PortRef {
                node: from.into(),
                port: "out".to_owned(),
            },
        )]),
        params: values(params),
    }
}

/// The reference graph without attention, with a noise layer after the embedding and one
/// before the head, and a setup whose registry knows that layer.
pub fn noisy_setup() -> Setup {
    let mut graph = mlp();
    let rewire = |graph: &mut Graph, node: &str, from: &str| {
        for candidate in &mut graph.nodes {
            if candidate.id.as_str() == node {
                candidate.inputs.insert(
                    "x".to_owned(),
                    PortRef {
                        node: from.into(),
                        port: "out".to_owned(),
                    },
                );
            }
        }
    };
    graph
        .nodes
        .push(node_after("noise_a", noise::ID, "emb", &[]));
    graph
        .nodes
        .push(node_after("noise_b", noise::ID, "l2", &[]));
    rewire(&mut graph, "l1", "noise_a");
    rewire(&mut graph, "out", "noise_b");
    let mut setup = Setup::new(graph);
    setup.registry.register(noise::block()).unwrap();
    setup
}

/// The tensors of floating point numbers in the bytes of a checkpoint, by name: the
/// trainable tensors under their own names, what the blocks keep under `state:`.
pub fn saved_tensors(bytes: &[u8]) -> BTreeMap<String, (Vec<usize>, Vec<f32>)> {
    let file = safetensors::SafeTensors::deserialize(bytes).unwrap();
    file.tensors()
        .into_iter()
        .filter(|(_, view)| view.dtype() == safetensors::Dtype::F32)
        .map(|(name, view)| {
            let values = view
                .data()
                .as_chunks::<4>()
                .0
                .iter()
                .map(|chunk| f32::from_le_bytes(*chunk))
                .collect();
            (name, (view.shape().to_vec(), values))
        })
        .collect()
}

/// The trainable tensors of a session as it is now, by name, read from a checkpoint.
pub fn parameters_of(session: &dyn Session) -> BTreeMap<String, (Vec<usize>, Vec<f32>)> {
    let scratch = Scratch::new("parameters");
    saved_tensors(&saved_bytes(session, &scratch, "now"))
        .into_iter()
        .filter(|(name, _)| !name.starts_with("state:"))
        .collect()
}

/// The bits of every number, for comparisons that have to be exact.
pub fn bits(values: &[f32]) -> Vec<u32> {
    values.iter().map(|value| value.to_bits()).collect()
}

/// The largest difference between `found` and `expected`, element by element. Both have
/// to hold the same number of values and every pair has to be finite: a NaN on either
/// side would vanish in a maximum, and a missing value would never be compared.
pub fn largest_difference(found: &[f32], expected: &[f64]) -> f64 {
    assert_eq!(
        found.len(),
        expected.len(),
        "{} values found, {} expected",
        found.len(),
        expected.len()
    );
    found
        .iter()
        .zip(expected)
        .enumerate()
        .map(|(place, (found, expected))| {
            assert!(
                found.is_finite() && expected.is_finite(),
                "element {place}: found {found}, expected {expected}"
            );
            (f64::from(*found) - expected).abs()
        })
        .fold(0.0, f64::max)
}
