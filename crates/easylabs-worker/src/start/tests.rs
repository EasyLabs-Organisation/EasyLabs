//! Starting weights with the real engine on the processor: bit for bit from a checkpoint
//! and from a model file, and every refusal before the session changes.

use super::{StartFile, StartKind, context_of, load};
use crate::{codes, graph_input::training_batch};
use easylabs_api::{Batch, CompileRequest, Engine, HostTensor, Session, TARGET};
use easylabs_core::Failure;
use easylabs_engine::{BurnEngine, LlamaShape, standard_registry};
use easylabs_ir::{
    BlockUse, DeviceChoice, Graph, Hardware, Limits, LoraSpec, LoraTarget, ParamValue,
    SafetyProfile, fingerprint,
};
use easylabs_weights::{WeightLimits, WeightsBuilder, WeightsReader};
use serde_json::json;
use std::{
    collections::BTreeMap,
    fs,
    path::PathBuf,
    sync::atomic::{AtomicU32, Ordering},
};

const ROWS: usize = 2;
const CONTEXT: usize = 8;

/// A project folder of one test.
struct Folder(PathBuf);

impl Folder {
    fn new() -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let root = std::env::temp_dir().join(format!(
            "easylabs-worker-start-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        Self(root)
    }

    /// Writes `bytes` to `name` and returns their checksum.
    fn write(&self, name: &str, bytes: &[u8]) -> String {
        fs::write(self.0.join(name), bytes).unwrap();
        fingerprint(bytes)
    }

    /// Saves `session` as `name` and returns the checksum of the checkpoint.
    fn save(&self, session: &dyn Session, name: &str) -> String {
        session.save(&self.0.join(name)).unwrap();
        fingerprint(&fs::read(self.0.join(name)).unwrap())
    }

    /// The tensors of the file `name` that belong to the model, as bit patterns.
    fn tensors(&self, name: &str) -> BTreeMap<String, Vec<u32>> {
        let mut reader = WeightsReader::open(&self.0.join(name), &unbounded()).unwrap();
        let names: Vec<String> = reader
            .header()
            .tensors()
            .iter()
            .map(|tensor| tensor.name().to_owned())
            .filter(|name| !name.starts_with("state:"))
            .collect();
        names
            .into_iter()
            .map(|name| {
                let values = reader.read_f32(&name).unwrap();
                (name, values.iter().map(|value| value.to_bits()).collect())
            })
            .collect()
    }

    /// The tensors `session` holds now.
    fn held(&self, session: &dyn Session) -> BTreeMap<String, Vec<u32>> {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let name = format!("held{}.safetensors", NEXT.fetch_add(1, Ordering::Relaxed));
        self.save(session, &name);
        self.tensors(&name)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn unbounded() -> WeightLimits {
    WeightLimits::unbounded()
}

fn limits() -> Limits {
    SafetyProfile::Standard.limits(&Hardware { memory_mib: 16_384 })
}

/// A small model of two layers, `width` wide.
fn small(width: usize) -> Graph {
    let graph = json!({
        "schema_version": 1, "name": "small",
        "nodes": [
            { "id": "ids", "block": "std.input_ids", "params": { "vocab": 256, "context": CONTEXT } },
            { "id": "emb", "block": "std.embedding", "inputs": { "x": { "node": "ids", "port": "out" } },
              "params": { "vocab": 256, "width": 8 } },
            { "id": "mid", "block": "std.linear", "inputs": { "x": { "node": "emb", "port": "out" } },
              "params": { "width": width } },
            { "id": "head", "block": "std.head", "inputs": { "x": { "node": "mid", "port": "out" } },
              "params": { "vocab": 256 } }
        ],
        "outputs": [{ "node": "head", "port": "out" }]
    });
    Graph::from_value(graph).unwrap()
}

/// A tiny model built like Llama.
fn llama() -> LlamaShape {
    LlamaShape {
        vocab: 256,
        width: 8,
        layers: 2,
        heads: 2,
        kv_heads: 1,
        hidden: 12,
        context: 32,
        theta: 10_000.0,
        epsilon: 1e-5,
        tied: true,
        attention_bias: false,
    }
}

/// The configuration file of [`llama`].
fn config() -> Vec<u8> {
    serde_json::to_vec(&json!({
        "model_type": "llama", "hidden_act": "silu", "vocab_size": 256, "hidden_size": 8,
        "num_hidden_layers": 2, "num_attention_heads": 2, "num_key_value_heads": 1,
        "intermediate_size": 12, "max_position_embeddings": 32, "rope_theta": 10_000.0,
        "rms_norm_eps": 1e-5, "tie_word_embeddings": true
    }))
    .unwrap()
}

/// The weight file of [`llama`] with made-up numbers, under its published names.
fn llama_file() -> Vec<u8> {
    let mut state = 1_u64;
    let mut number = || {
        state = state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        ((state >> 40) as f32 / (1_u32 << 24) as f32 - 0.5) * 0.2
    };
    let mut builder = WeightsBuilder::new();
    let mut add = |name: &str, shape: Vec<u64>| {
        let count = shape.iter().product::<u64>();
        let values: Vec<f32> = (0..count).map(|_| number()).collect();
        builder.add_f32(name, shape, &values).unwrap();
    };
    add("model.embed_tokens.weight", vec![256, 8]);
    for layer in 0..2 {
        let name = |part: &str| format!("model.layers.{layer}.{part}.weight");
        add(&name("input_layernorm"), vec![8]);
        add(&name("self_attn.q_proj"), vec![8, 8]);
        add(&name("self_attn.k_proj"), vec![4, 8]);
        add(&name("self_attn.v_proj"), vec![4, 8]);
        add(&name("self_attn.o_proj"), vec![8, 8]);
        add(&name("post_attention_layernorm"), vec![8]);
        add(&name("mlp.gate_proj"), vec![12, 8]);
        add(&name("mlp.up_proj"), vec![12, 8]);
        add(&name("mlp.down_proj"), vec![8, 12]);
    }
    add("model.norm.weight", vec![8]);
    builder.to_bytes(&unbounded()).unwrap()
}

/// A session for `graph` whose random starting weights follow `seed`.
fn session(graph: &Graph, seed: u64) -> Box<dyn Session> {
    let used = |id: &str, params: &[(&str, f64)]| BlockUse {
        id: id.into(),
        params: params
            .iter()
            .map(|(name, value)| ((*name).to_owned(), ParamValue::Float(*value)))
            .collect(),
    };
    let context = context_of(graph).unwrap();
    BurnEngine::new()
        .compile(&CompileRequest {
            graph,
            registry: &standard_registry().unwrap(),
            limits: &limits(),
            batch: &training_batch(ROWS, context),
            loss: &used("std.cross_entropy", &[]),
            optimizer: &used("std.adamw", &[]),
            schedule: &used("std.constant", &[("lr", 0.01)]),
            total_steps: 10,
            device: DeviceChoice::Cpu,
            seed,
        })
        .unwrap()
}

/// A batch of bytes that count up.
fn batch(context: usize) -> Batch {
    let numbers = |shift: usize| {
        let values = (0..ROWS * context)
            .map(|at| ((at * 7 + shift) % 256) as i64)
            .collect();
        HostTensor::i64(vec![ROWS, context], values).unwrap()
    };
    Batch::from([
        ("ids".to_owned(), numbers(0)),
        (TARGET.to_owned(), numbers(7)),
    ])
}

/// Requires `start` to be refused for a session of `graph`, and the session to be as it was.
fn refused(folder: &Folder, graph: &Graph, start: &StartFile<'_>) -> Failure {
    let mut fresh = session(graph, 5);
    let before = folder.held(fresh.as_ref());
    let failure = load(fresh.as_mut(), graph, &folder.0, start, &limits()).unwrap_err();
    assert_eq!(folder.held(fresh.as_ref()), before, "{failure}");
    let root = folder.0.display().to_string();
    assert!(!failure.message.contains(&root), "{failure}");
    failure
}

#[test]
fn a_run_starts_with_exactly_the_weights_of_a_checkpoint() {
    let folder = Folder::new();
    let graph = small(12);
    let mut first = session(&graph, 1);
    for _ in 0..3 {
        first.train_step(&batch(CONTEXT)).unwrap();
    }
    let sha256 = folder.save(first.as_ref(), "a.safetensors");
    let trained = folder.tensors("a.safetensors");

    let mut second = session(&graph, 2);
    assert_ne!(folder.held(second.as_ref()), trained);
    let start = StartFile {
        file: "a.safetensors",
        sha256: &sha256,
        kind: StartKind::Checkpoint,
    };
    load(second.as_mut(), &graph, &folder.0, &start, &limits()).unwrap();
    assert_eq!(folder.held(second.as_ref()), trained);
    // It is a new run: no step of the other one counts, and its optimizer starts empty, so
    // the first step differs from the fourth of the other run but not in its loss.
    assert_eq!(second.steps_done(), 0);
    let (here, there) = (
        second.train_step(&batch(CONTEXT)).unwrap(),
        first.train_step(&batch(CONTEXT)).unwrap(),
    );
    assert_eq!(here.step, 0);
    assert_eq!(here.loss.to_bits(), there.loss.to_bits());
}

#[test]
fn a_run_starts_with_the_numbers_of_a_model_file() {
    let folder = Folder::new();
    let weights = folder.write("model.safetensors", &llama_file());
    let config = folder.write("config.json", &config());
    let start = StartFile {
        file: "model.safetensors",
        sha256: &weights,
        kind: StartKind::LlamaModel {
            config: "config.json",
            config_sha256: &config,
        },
    };
    let published = folder.tensors("model.safetensors");
    // The full length of the model and a shorter one hold the same weights.
    for context in [32, CONTEXT] {
        let mut graph = LlamaShape { context, ..llama() }.graph().unwrap();
        graph.name = "my model".to_owned();
        let mut fresh = session(&graph, 3);
        load(fresh.as_mut(), &graph, &folder.0, &start, &limits()).unwrap();
        let held = folder.held(fresh.as_ref());
        assert_eq!(held.len(), published.len());
        assert_eq!(held["embed/weight"], published["model.embed_tokens.weight"]);
        assert_eq!(held["norm/gain"], published["model.norm.weight"]);
        // A matrix is stored as [outputs, inputs] and held as [inputs, outputs].
        let (key, stored) = (
            &held["l1_attn/key"],
            &published["model.layers.1.self_attn.k_proj.weight"],
        );
        for output in 0..4 {
            for input in 0..8 {
                assert_eq!(key[input * 4 + output], stored[output * 8 + input]);
            }
        }
        for _ in 0..2 {
            assert!(fresh.train_step(&batch(context)).unwrap().loss.is_finite());
        }
    }
}

#[test]
fn a_file_that_is_not_the_recorded_one_is_refused() {
    let folder = Folder::new();
    let graph = small(12);
    let sha256 = folder.save(session(&graph, 1).as_ref(), "a.safetensors");
    let start = StartFile {
        file: "a.safetensors",
        sha256: &sha256,
        kind: StartKind::Checkpoint,
    };
    // One bit of the last number.
    let mut bytes = fs::read(folder.0.join("a.safetensors")).unwrap();
    *bytes.last_mut().unwrap() ^= 1;
    folder.write("a.safetensors", &bytes);
    assert_eq!(refused(&folder, &graph, &start).code, "EL-IR-314");
    fs::remove_file(folder.0.join("a.safetensors")).unwrap();
    assert_eq!(refused(&folder, &graph, &start).code, "EL-IR-311");
    let outside = StartFile {
        file: "../a.safetensors",
        ..start
    };
    assert_eq!(refused(&folder, &graph, &outside).code, "EL-IR-301");
}

#[test]
fn a_changed_configuration_is_refused() {
    let folder = Folder::new();
    let weights = folder.write("model.safetensors", &llama_file());
    let recorded = folder.write("config.json", &config());
    let mut changed = config();
    changed.push(b'\n');
    folder.write("config.json", &changed);
    let start = StartFile {
        file: "model.safetensors",
        sha256: &weights,
        kind: StartKind::LlamaModel {
            config: "config.json",
            config_sha256: &recorded,
        },
    };
    let failure = refused(&folder, &llama().graph().unwrap(), &start);
    assert_eq!(failure.code, "EL-IR-314", "{failure}");
}

#[test]
fn a_checkpoint_of_another_model_is_refused() {
    let folder = Folder::new();
    let sha256 = folder.save(session(&small(12), 1).as_ref(), "a.safetensors");
    let start = StartFile {
        file: "a.safetensors",
        sha256: &sha256,
        kind: StartKind::Checkpoint,
    };
    let failure = refused(&folder, &small(16), &start);
    assert_eq!(failure.code, "EL-ENGINE-307", "{failure}");
}

#[test]
fn a_checkpoint_with_an_adapter_is_not_taken_without_it() {
    let folder = Folder::new();
    let graph = small(12);
    let mut adapted = session(&graph, 1);
    adapted
        .adapt(&LoraSpec {
            rank: 2,
            alpha: 4.0,
            targets: vec![LoraTarget {
                tensor: "mid/weight".to_owned(),
                block: None,
            }],
        })
        .unwrap();
    let sha256 = folder.save(adapted.as_ref(), "a.safetensors");
    let start = StartFile {
        file: "a.safetensors",
        sha256: &sha256,
        kind: StartKind::Checkpoint,
    };
    let failure = refused(&folder, &graph, &start);
    assert_eq!(failure.code, codes::START_CHECKPOINT, "{failure}");
}

#[test]
fn a_model_only_fits_its_own_graph_and_a_configuration_the_engine_builds() {
    let folder = Folder::new();
    let weights = folder.write("model.safetensors", &llama_file());
    let good = folder.write("config.json", &config());
    let start = |config_sha256| StartFile {
        file: "model.safetensors",
        sha256: &weights,
        kind: StartKind::LlamaModel {
            config: "config.json",
            config_sha256,
        },
    };
    // Another graph, a setting no weight shows, and sequences longer than the model takes.
    for graph in [
        small(12),
        LlamaShape {
            theta: 500.0,
            ..llama()
        }
        .graph()
        .unwrap(),
        LlamaShape {
            context: 64,
            ..llama()
        }
        .graph()
        .unwrap(),
    ] {
        let failure = refused(&folder, &graph, &start(&good));
        assert_eq!(failure.code, codes::START_GRAPH, "{failure}");
    }
    let other = folder.write("config.json", br#"{ "model_type": "mamba" }"#);
    let failure = refused(&folder, &llama().graph().unwrap(), &start(&other));
    assert_eq!(failure.code, codes::START_CONFIG, "{failure}");
}
