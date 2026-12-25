//! Builders shared by the integration tests.

#![allow(dead_code)]

pub mod student;

use easylabs_compare::{
    CompareLimits, CompareOptions, Comparison, Design, Judgement, RunRecord, Variant, compare,
};
use easylabs_ir::{
    BlockId, BlockSource, BlockUse, DeviceChoice, EngineInfo, Event, EventLog, Graph, Hardware,
    JsonFile, Limits, ParamValue, Recipe, RunManifest, SCHEMA_VERSION, SafetyProfile,
};
use std::collections::BTreeMap;

pub const SHA_A: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
pub const SHA_B: &str = "fedcba9876543210fedcba9876543210fedcba9876543210fedcba9876543210";

pub fn learning_limits() -> Limits {
    SafetyProfile::Learning.limits(&Hardware { memory_mib: 16_384 })
}

pub fn compare_limits() -> CompareLimits {
    CompareLimits {
        max_log_bytes: 10_000_000,
        max_events: 100_000,
        max_graph_nodes: 1_000,
        max_runs: 100,
        max_variants: 10,
    }
}

pub fn started(run: &str, step: u64) -> Event {
    Event::Started {
        schema_version: SCHEMA_VERSION,
        run_id: run.into(),
        step,
        device: "cpu".into(),
        inputs_sha256: None,
    }
}

pub fn step(step: u64, loss: f64, learning_rate: f64) -> Event {
    Event::Step {
        step,
        loss,
        learning_rate,
    }
}

/// Steps `from..=from + losses.len() - 1` with a learning rate of `0.1 / step`.
pub fn steps_from(from: u64, losses: &[f64]) -> Vec<Event> {
    losses
        .iter()
        .enumerate()
        .map(|(offset, loss)| {
            let at = from + offset as u64;
            step(at, *loss, 0.1 / at as f64)
        })
        .collect()
}

pub fn checkpoint(step: u64) -> Event {
    Event::Checkpoint {
        step,
        file: format!("checkpoints/step-{step}.safetensors"),
        sha256: SHA_A.into(),
    }
}

/// A log written as a worker writes it and read as the file would be read.
pub fn log(events: Vec<Event>) -> EventLog {
    let bytes: Vec<u8> = events
        .iter()
        .flat_map(|event| event.to_line().unwrap().into_bytes())
        .collect();
    EventLog::parse(&bytes).unwrap()
}

/// A log put together directly, so that it can hold what a line cannot: a number that is
/// not finite.
pub fn raw_log(events: Vec<Event>) -> EventLog {
    EventLog {
        events,
        torn_tail: false,
    }
}

/// The events of a run that went from step 0 to its last step in one go.
pub fn complete_events(run: &str, losses: &[f64]) -> Vec<Event> {
    let last = losses.len() as u64;
    let mut events = vec![started(run, 0)];
    events.extend(steps_from(1, losses));
    events.push(checkpoint(last));
    events.push(Event::Finished {
        step: last,
        loss: *losses.last().unwrap(),
    });
    events
}

pub fn manifest(run: &str) -> RunManifest {
    RunManifest {
        schema_version: SCHEMA_VERSION,
        run_id: run.into(),
        created_utc: "2026-12-19T08:00:00Z".into(),
        recipe_sha256: SHA_A.into(),
        graph_sha256: SHA_B.into(),
        dataset_sha256: SHA_A.into(),
        blocks: Vec::new(),
        engine: EngineInfo {
            name: "burn".into(),
            version: "0.22.1".into(),
        },
        device: "cpu".into(),
        profile: SafetyProfile::Learning,
        free_profile_confirmed: false,
        limits: learning_limits(),
        start: None,
        files: Vec::new(),
    }
}

pub fn block_use(id: &str, params: &[(&str, ParamValue)]) -> BlockUse {
    BlockUse {
        id: BlockId::new(id),
        params: params
            .iter()
            .map(|(name, value)| ((*name).to_owned(), value.clone()))
            .collect::<BTreeMap<_, _>>(),
    }
}

/// A recipe of ten steps that trains with AdamW at a learning rate of 0.001.
pub fn recipe() -> Recipe {
    Recipe {
        schema_version: SCHEMA_VERSION,
        graph: "graphs/tiny.json".into(),
        data: "data/tiny.json".into(),
        loss: block_use("std.cross_entropy", &[]),
        optimizer: block_use(
            "std.adamw",
            &[
                ("lr", ParamValue::Float(0.001)),
                ("weight_decay", ParamValue::Float(0.01)),
            ],
        ),
        schedule: block_use("std.constant", &[]),
        steps: 10,
        batch: 8,
        seed: 1,
        device: DeviceChoice::Cpu,
        checkpoint_every: 5,
        start: None,
        adapter: None,
        preference: None,
    }
}

pub fn block_source(id: &str, sha256: &str) -> BlockSource {
    BlockSource {
        id: BlockId::new(id),
        file: format!("blocks/{id}.formula"),
        sha256: sha256.into(),
    }
}

/// A graph of three nodes: input, embedding, head.
pub fn graph() -> Graph {
    Graph::from_json(
        br#"{
          "schema_version": 1,
          "name": "tiny",
          "nodes": [
            { "id": "ids", "block": "std.input_ids", "params": { "vocab": 259 } },
            { "id": "emb", "block": "std.embedding", "inputs": { "x": { "node": "ids", "port": "out" } }, "params": { "width": 16 } },
            { "id": "head", "block": "std.head", "inputs": { "x": { "node": "emb", "port": "out" } } }
          ],
          "outputs": [ { "node": "head", "port": "out" } ]
        }"#,
    )
    .unwrap()
}

/// A manifest that pins the recipe and the graph as a core would write it.
pub fn pinned_manifest(run: &str, recipe: &Recipe, graph: &Graph) -> RunManifest {
    let mut manifest = manifest(run);
    manifest.recipe_sha256 = recipe.fingerprint().unwrap();
    manifest.graph_sha256 = graph.fingerprint().unwrap();
    manifest
}

/// A finished run of `losses.len()` steps with the given recipe and graph; the recipe's
/// step count is set to match.
pub fn record(run: &str, recipe: &Recipe, graph: &Graph, losses: &[f64]) -> RunRecord {
    record_with(run, recipe, graph, losses, |_| {})
}

/// Like [`record`], with a change to the manifest before the run is read.
pub fn record_with(
    run: &str,
    recipe: &Recipe,
    graph: &Graph,
    losses: &[f64],
    edit: impl FnOnce(&mut RunManifest),
) -> RunRecord {
    let mut recipe = recipe.clone();
    recipe.steps = losses.len() as u64;
    let mut manifest = pinned_manifest(run, &recipe, graph);
    edit(&mut manifest);
    RunRecord::new(
        manifest,
        recipe,
        graph.clone(),
        &log(complete_events(run, losses)),
        &learning_limits(),
        &compare_limits(),
    )
    .unwrap()
}

/// A run read from the given events; the recipe is used as it is.
pub fn record_events(run: &str, recipe: &Recipe, graph: &Graph, events: Vec<Event>) -> RunRecord {
    let manifest = pinned_manifest(run, recipe, graph);
    RunRecord::new(
        manifest,
        recipe.clone(),
        graph.clone(),
        &log(events),
        &learning_limits(),
        &compare_limits(),
    )
    .unwrap()
}

pub fn with_lr(lr: f64) -> Recipe {
    let mut recipe = recipe();
    recipe
        .optimizer
        .params
        .insert("lr".into(), ParamValue::Float(lr));
    recipe
}

/// Runs of one variant: one run per seed, each ending at the given final loss after the same
/// three steps before it.
pub fn variant_ending_at(label: &str, recipe: &Recipe, finals: &[f64]) -> Variant {
    let runs = finals
        .iter()
        .enumerate()
        .map(|(index, last)| {
            let mut recipe = recipe.clone();
            recipe.seed = index as u64 + 1;
            record(
                &format!("{label}-{}", recipe.seed),
                &recipe,
                &graph(),
                &[4.0, 3.0, 2.0, *last],
            )
        })
        .collect();
    Variant {
        label: label.into(),
        runs,
    }
}

/// One run of one variant with the given losses.
pub fn single(label: &str, recipe: &Recipe, losses: &[f64]) -> Variant {
    Variant {
        label: label.into(),
        runs: vec![record(&format!("{label}-run"), recipe, &graph(), losses)],
    }
}

pub fn run_compare(variants: &[Variant]) -> Comparison {
    compare(variants, &CompareOptions::standard(), &compare_limits()).unwrap()
}

/// The standard options, with the runs of different variants stated to be independent even
/// where they share a seed.
pub fn independent() -> CompareOptions {
    let mut options = CompareOptions::standard();
    options.design = Design::Independent;
    options
}

/// A comparison with [`independent`] options.
pub fn compare_independent(variants: &[Variant]) -> Comparison {
    compare(variants, &independent(), &compare_limits()).unwrap()
}

pub fn verdict_of(comparison: &Comparison, index: usize) -> &Judgement {
    &comparison.results.as_ref().unwrap().verdicts[index].judgement
}

pub fn close(found: f64, expected: f64) {
    assert!(
        (found - expected).abs() <= 1e-9,
        "found {found}, expected {expected}"
    );
}

/// A small generator of pseudo-random numbers (SplitMix64, Steele, Lea and Flood, OOPSLA
/// 2014), so that a rule can be tried on many cases from a fixed seed without a dependency.
pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Self {
        Self(seed)
    }

    pub fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// A whole number from `low` to `high`, both included.
    pub fn range(&mut self, low: u64, high: u64) -> u64 {
        low + self.next_u64() % (high - low + 1)
    }

    /// A number in `[0, 1)`.
    pub fn unit(&mut self) -> f64 {
        (self.next_u64() >> 11) as f64 / (1_u64 << 53) as f64
    }

    /// A number in `[low, high)`.
    pub fn between(&mut self, low: f64, high: f64) -> f64 {
        low + (high - low) * self.unit()
    }

    pub fn pick<T: Copy>(&mut self, choices: &[T]) -> T {
        choices[self.range(0, choices.len() as u64 - 1) as usize]
    }

    pub fn shuffle<T>(&mut self, values: &mut [T]) {
        for index in (1..values.len()).rev() {
            let other = self.range(0, index as u64) as usize;
            values.swap(index, other);
        }
    }
}
