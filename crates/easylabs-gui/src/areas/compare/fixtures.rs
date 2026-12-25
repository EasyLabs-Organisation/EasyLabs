//! Runs made up for the tests of the area: recipes, a graph, manifests that pin them, and
//! logs, put together as the core would hand them out.

use super::curve::RawCurve;
use super::data::{Bounds, GraphSource, LoadedRun, RunGraph};
use easylabs_compare::{CompareLimits, RunRecord};
use easylabs_ir::{
    BlockId, BlockUse, DeviceChoice, EngineInfo, Event, EventLog, Graph, Hardware, JsonFile as _,
    Limits, ParamValue, Recipe, RunManifest, SCHEMA_VERSION, SafetyProfile,
};
use easylabs_workbench::RunId;
use std::collections::BTreeMap;

pub const DATA_SHA: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
pub const OTHER_SHA: &str = "fedcba9876543210fedcba9876543210fedcba9876543210fedcba9876543210";

pub fn limits() -> Limits {
    SafetyProfile::Learning.limits(&Hardware { memory_mib: 16_384 })
}

pub fn bounds() -> Bounds {
    Bounds {
        max_selected: 64,
        max_curve_points: 100_000,
        display_points: 400,
        compare: CompareLimits {
            max_log_bytes: 10_000_000,
            max_events: 100_000,
            max_graph_nodes: 1_000,
            max_runs: 100,
            max_variants: 10,
        },
    }
}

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

fn block_use(id: &str, params: &[(&str, ParamValue)]) -> BlockUse {
    BlockUse {
        id: BlockId::new(id),
        params: params
            .iter()
            .map(|(name, value)| ((*name).to_owned(), value.clone()))
            .collect::<BTreeMap<_, _>>(),
    }
}

/// A recipe of four steps with AdamW at learning rate `lr` and the given seed.
pub fn recipe(seed: u64, lr: f64) -> Recipe {
    Recipe {
        schema_version: SCHEMA_VERSION,
        graph: "graphs/tiny.json".into(),
        data: "data/tiny.json".into(),
        loss: block_use("std.cross_entropy", &[]),
        optimizer: block_use("std.adamw", &[]),
        schedule: block_use("std.constant", &[("lr", ParamValue::Float(lr))]),
        steps: 4,
        batch: 8,
        seed,
        device: DeviceChoice::Cpu,
        checkpoint_every: 2,
        start: None,
        adapter: None,
        preference: None,
    }
}

/// The events of a run that went through all `losses` in one go.
pub fn events(run: &str, losses: &[f64]) -> Vec<Event> {
    let last = losses.len() as u64;
    let mut events = vec![Event::Started {
        schema_version: SCHEMA_VERSION,
        run_id: run.into(),
        step: 0,
        device: "cpu".into(),
        inputs_sha256: None,
    }];
    events.extend(losses.iter().enumerate().map(|(index, loss)| Event::Step {
        step: index as u64 + 1,
        loss: *loss,
        learning_rate: 0.01,
    }));
    events.push(Event::Checkpoint {
        step: last,
        file: format!("checkpoints/step-{last}.safetensors"),
        sha256: DATA_SHA.into(),
    });
    events.push(Event::Finished {
        step: last,
        loss: *losses.last().unwrap(),
    });
    events
}

/// A manifest that pins `recipe` and the test graph.
pub fn manifest(run: &str, recipe: &Recipe) -> RunManifest {
    RunManifest {
        schema_version: SCHEMA_VERSION,
        run_id: run.into(),
        created_utc: "2026-12-19T08:00:00Z".into(),
        recipe_sha256: recipe.fingerprint().unwrap(),
        graph_sha256: graph().fingerprint().unwrap(),
        dataset_sha256: DATA_SHA.into(),
        blocks: Vec::new(),
        engine: EngineInfo {
            name: "burn".into(),
            version: "0.22.1".into(),
        },
        device: "cpu".into(),
        profile: SafetyProfile::Learning,
        free_profile_confirmed: false,
        limits: limits(),
        start: None,
        files: Vec::new(),
    }
}

/// A finished run with the test graph, read as the area reads it.
pub fn loaded(run: &str, recipe: Recipe, losses: &[f64]) -> LoadedRun {
    loaded_with(run, recipe, losses, |_| {})
}

/// Like [`loaded`], with a change to the manifest first.
pub fn loaded_with(
    run: &str,
    mut recipe: Recipe,
    losses: &[f64],
    edit: impl FnOnce(&mut RunManifest),
) -> LoadedRun {
    recipe.steps = losses.len() as u64;
    let mut manifest = manifest(run, &recipe);
    edit(&mut manifest);
    let log = EventLog {
        events: events(run, losses),
        torn_tail: false,
    };
    let record = RunRecord::new(
        manifest.clone(),
        recipe.clone(),
        graph(),
        &log,
        &limits(),
        &bounds().compare,
    );
    LoadedRun {
        id: RunId::new(run),
        status: log.status(),
        manifest,
        recipe,
        curve: RawCurve::from_log(&log, 100_000),
        graph: RunGraph::Found {
            graph: graph(),
            source: GraphSource::Run,
        },
        record: Some(record),
    }
}

/// Runs of one variant, one per seed from 1, each with three steps before its final loss.
pub fn variant(prefix: &str, lr: f64, finals: &[f64]) -> Vec<LoadedRun> {
    finals
        .iter()
        .enumerate()
        .map(|(index, last)| {
            let seed = index as u64 + 1;
            loaded(
                &format!("{prefix}-{seed}"),
                recipe(seed, lr),
                &[4.0, 3.0, 2.5, *last],
            )
        })
        .collect()
}
