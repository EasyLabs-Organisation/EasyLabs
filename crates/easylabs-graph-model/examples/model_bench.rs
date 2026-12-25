//! Measures the time targets that the model alone decides, on 4,096 nodes:
//!
//! - 100,000 hit tests at random points (target: at most 50 ms together),
//! - one edit and its undo (target: at most 1 ms),
//! - `auto_layout` (target: at most 200 ms),
//!
//! and, for orientation, building the geometry cache from scratch and syncing it after one
//! moved node. Prints one JSON line per case. Run in release under the build cap:
//!
//! ```text
//! run --release --locked --offline -p easylabs-graph-model --features testing --example model_bench
//! ```

use easylabs_api::Generator;
use easylabs_graph_model::testing::synthetic_graph;
use easylabs_graph_model::{
    CanvasPoint, DEFAULT_CELL, EditLabel, Entry, GeometryCache, GraphDoc, GraphLayout, History,
    LayoutSpacing, NodeMetrics, auto_layout,
};
use easylabs_ir::ParamValue;
use std::collections::BTreeSet;
use std::hint::black_box;
use std::time::{Duration, Instant};

const NODES: usize = 4096;
const FAN_IN: usize = 2;
const SEED: u64 = 2026;

fn metrics() -> NodeMetrics {
    NodeMetrics {
        header_height: 28.0,
        row_height: 22.0,
        min_width: 160.0,
        port_radius: 5.0,
        port_hit_radius: 10.0,
    }
}

fn millis(duration: Duration) -> f64 {
    duration.as_secs_f64() * 1000.0
}

fn report(case: &str, samples: &mut [f64], target_ms: Option<f64>) {
    samples.sort_by(f64::total_cmp);
    let pick = |fraction: f64| samples[((samples.len() - 1) as f64 * fraction).round() as usize];
    let target = target_ms.map_or("null".to_owned(), |target| format!("{target}"));
    println!(
        "{{\"case\": \"{case}\", \"nodes\": {NODES}, \"runs\": {}, \"median_ms\": {:.4}, \"p95_ms\": {:.4}, \"max_ms\": {:.4}, \"target_ms\": {target}}}",
        samples.len(),
        pick(0.5),
        pick(0.95),
        pick(1.0),
    );
}

/// 100,000 hit tests at random points of the content, 11 times.
fn hit_bench(cache: &GeometryCache) -> Vec<f64> {
    let bounds = cache.content_bounds().unwrap_or_default();
    let mut generator = Generator::new(SEED);
    let points: Vec<CanvasPoint> = (0..100_000)
        .map(|_| {
            CanvasPoint::new(
                generator.uniform(bounds.min.x, bounds.max.x),
                generator.uniform(bounds.min.y, bounds.max.y),
            )
        })
        .collect();
    let mut runs = Vec::new();
    for _ in 0..11 {
        let started = Instant::now();
        for point in &points {
            black_box(cache.hit_test(*point, 6.0));
        }
        runs.push(millis(started.elapsed()));
    }
    runs
}

fn main() {
    let synthetic = synthetic_graph(NODES, FAN_IN, SEED);
    let catalog = synthetic.catalog;
    let metrics = metrics();

    let mut layout_runs = Vec::new();
    for _ in 0..11 {
        let started = Instant::now();
        black_box(auto_layout(
            &synthetic.graph,
            &catalog,
            &metrics,
            &LayoutSpacing::default(),
        ));
        layout_runs.push(millis(started.elapsed()));
    }
    report("auto_layout", &mut layout_runs, Some(200.0));

    let (mut doc, _) = match GraphDoc::new(synthetic.graph, synthetic.layout) {
        Ok(opened) => opened,
        Err(error) => {
            eprintln!("model_bench: {error}");
            std::process::exit(1);
        }
    };
    let mut build_runs = Vec::new();
    let mut cache = GeometryCache::new(metrics, DEFAULT_CELL);
    for _ in 0..11 {
        let started = Instant::now();
        let mut fresh = GeometryCache::new(metrics, DEFAULT_CELL);
        fresh.sync(&doc, &catalog);
        build_runs.push(millis(started.elapsed()));
        cache = fresh;
    }
    report("cache build", &mut build_runs, None);

    let mut hit_runs = hit_bench(&cache);
    report("hit_test x100000", &mut hit_runs, Some(50.0));
    for cell in [64.0, 128.0, 512.0] {
        let mut other = GeometryCache::new(metrics, cell);
        other.sync(&doc, &catalog);
        let mut runs = hit_bench(&other);
        report(
            &format!("hit_test x100000, cell {cell}"),
            &mut runs,
            Some(50.0),
        );
    }
    // The same graph as `auto_layout` places it: the layout an opened file without
    // positions gets, with shorter wires than the synthetic grid.
    let places = auto_layout(doc.graph(), &catalog, &metrics, &LayoutSpacing::default());
    let mut layout = GraphLayout::empty();
    layout.positions = places
        .into_iter()
        .map(|(id, at)| (id, [at.x, at.y]))
        .collect();
    if let Ok((laid_out, _)) = GraphDoc::new(doc.graph().clone(), layout) {
        let mut other = GeometryCache::new(metrics, DEFAULT_CELL);
        other.sync(&laid_out, &catalog);
        let mut runs = hit_bench(&other);
        report("hit_test x100000, auto layout", &mut runs, Some(50.0));
    }

    let mut history = History::new(1000);
    let kinds = ["set param", "move", "remove"];
    let mut edit_runs: Vec<Vec<f64>> = vec![Vec::new(); kinds.len()];
    for run in 0..300 {
        let kind = run % kinds.len();
        let node = doc.graph().nodes[(run * 17) % NODES].id.clone();
        let started = Instant::now();
        let edit = match kind {
            0 => doc.plan_set_param(&node, "scale", Some(ParamValue::Float(0.5))),
            1 => doc.plan_move(&[(node.clone(), CanvasPoint::new(run as f32, 0.0))]),
            _ => doc.plan_remove(&BTreeSet::from([node.clone()])),
        };
        let Ok(edit) = edit else {
            continue;
        };
        let entry = Entry {
            edit,
            label: EditLabel::Connect,
            merge: None,
        };
        if history.commit(&mut doc, entry).is_err() || history.undo(&mut doc).is_err() {
            eprintln!("model_bench: an edit failed");
            std::process::exit(1);
        }
        edit_runs[kind].push(millis(started.elapsed()));
    }
    for (kind, runs) in kinds.iter().zip(&mut edit_runs) {
        report(&format!("plan, apply and undo: {kind}"), runs, Some(1.0));
    }

    // One moved node after a fully synced cache, as during a drag.
    let mut sync_runs = Vec::new();
    for run in 0..100 {
        cache.sync(&doc, &catalog);
        let node = doc.graph().nodes[(run * 31) % NODES].id.clone();
        let Ok(edit) = doc.plan_move(&[(node, CanvasPoint::new(-500.0 - run as f32, -500.0))])
        else {
            continue;
        };
        if doc.apply(&edit).is_err() {
            continue;
        }
        let started = Instant::now();
        cache.sync(&doc, &catalog);
        sync_runs.push(millis(started.elapsed()));
    }
    report("cache sync after one move", &mut sync_runs, None);
}
