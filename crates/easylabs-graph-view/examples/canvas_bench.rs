//! Measures the canvas of the graph editor on large graphs.
//!
//! For graphs of three shapes (a chain, 32 chains side by side, densely wired) and several
//! sizes, placed by `auto_layout`, it measures:
//!
//! - `layout`: `auto_layout` of the whole graph,
//! - `cache`: building the geometry from scratch,
//! - `hit`: 100,000 hit tests at random points of the content,
//! - `arrange`: what the command "arrange" costs before the next frame can draw: `arrange`
//!   for the other flow direction (so that every node moves), applying the edit and syncing
//!   the geometry with the sizes of that direction, and the same as a `LayoutJob`: what
//!   starting it and installing its result cost in the frame, and what runs on the worker,
//! - frames of a 1280×800 window without a renderer, each the egui pass with the canvas
//!   plus the tessellation of its shapes, with the accessibility tree off and on:
//!   - `pan`: zoom 1, the view moved by the wheel in every frame,
//!   - `fit`: the zoom that fits the whole graph into the view, or the smallest, moved a
//!     little in every frame,
//!   - `idle`: frames without any input (work in frames where nothing changes).
//!
//! Every case prints one JSON line with the median, the 95th percentile and the worst value
//! in milliseconds; frame cases add the nodes drawn and the elements of the accessibility
//! tree in the last frame. Run in release under the build cap:
//!
//! ```text
//! run --release --locked --offline -p easylabs-graph-view --example canvas_bench
//! ```
//!
//! Arguments narrow the run: `--sizes 1000,4096`, `--shapes chain,dense`, `--frames 300`,
//! `--budget 10` (seconds per frame case at most; at least 20 frames are measured), and
//! `--hold 4096` keeps a canvas of that many dense nodes on screen for 10 seconds after the
//! measurements, so that the memory of the process can be read from outside.

use easylabs_api::Generator;
use easylabs_egui_kit::{ThemeSettings, apply_theme_settings};
use easylabs_graph_model::testing::{GraphShape, shaped_graph};
use easylabs_graph_model::{
    Annotations, CanvasPoint, DEFAULT_CELL, EditLabel, EditorConfig, EditorSizing, EditorState,
    GeometryCache, GraphDoc, GraphLayout, LayoutSpacing, PortCatalog, ScreenPoint, ScreenRect,
    ScreenVec, ViewTransform, auto_layout,
};
use easylabs_graph_view::{
    CanvasDecor, CanvasStats, CanvasTexts, FlowDirection, GraphCanvas, LayoutJob, ViewSettings,
    arrange, metrics_for,
};
use easylabs_ir::{DType, Dim, GraphLimits, Language, TensorType};
use easylabs_theme::{DesignTokens, Scale, ThemeKind};
use egui::{Context, Event, MouseWheelSource, MouseWheelUnit, Pos2, RawInput, Rect, Vec2};
use std::hint::black_box;
use std::time::{Duration, Instant};

const WINDOW: [f32; 2] = [1280.0, 800.0];
const SEED: u64 = 2026;
const HITS: usize = 100_000;

/// What to measure.
struct Options {
    sizes: Vec<usize>,
    shapes: Vec<GraphShape>,
    frames: usize,
    budget: Duration,
    hold: Option<usize>,
}

impl Options {
    fn parse() -> Result<Self, String> {
        let mut options = Self {
            sizes: vec![10, 100, 1000, 4096, 5000, 20_000],
            shapes: GraphShape::ALL.to_vec(),
            frames: 300,
            budget: Duration::from_secs(10),
            hold: None,
        };
        let mut args = std::env::args().skip(1);
        while let Some(flag) = args.next() {
            let value = args.next().ok_or_else(|| format!("{flag} needs a value"))?;
            let number = |text: &str| {
                text.trim()
                    .parse::<usize>()
                    .map_err(|error| format!("{flag}: {error}"))
            };
            match flag.as_str() {
                "--sizes" => {
                    options.sizes = value.split(',').map(number).collect::<Result<_, _>>()?;
                }
                "--shapes" => {
                    options.shapes = value
                        .split(',')
                        .map(|name| {
                            GraphShape::ALL
                                .into_iter()
                                .find(|shape| shape.name() == name.trim())
                                .ok_or_else(|| format!("unknown shape {name}"))
                        })
                        .collect::<Result<_, _>>()?;
                }
                "--frames" => options.frames = number(&value)?,
                "--budget" => options.budget = Duration::from_secs(number(&value)? as u64),
                "--hold" => options.hold = Some(number(&value)?),
                other => return Err(format!("unknown argument {other}")),
            }
        }
        Ok(options)
    }
}

fn millis(duration: Duration) -> f64 {
    duration.as_secs_f64() * 1000.0
}

/// Median, 95th percentile and worst value of `samples`.
fn stats(samples: &mut [f64]) -> (f64, f64, f64) {
    if samples.is_empty() {
        return (0.0, 0.0, 0.0);
    }
    samples.sort_by(f64::total_cmp);
    let pick = |fraction: f64| samples[((samples.len() - 1) as f64 * fraction).round() as usize];
    (pick(0.5), pick(0.95), pick(1.0))
}

fn report(case: &str, shape: GraphShape, nodes: usize, extra: &str, samples: &mut [f64]) {
    let runs = samples.len();
    let (median, p95, max) = stats(samples);
    println!(
        "{{\"case\": \"{case}\", \"shape\": \"{}\", \"nodes\": {nodes}, \"runs\": {runs}, \"median_ms\": {median:.3}, \"p95_ms\": {p95:.3}, \"max_ms\": {max:.3}{extra}}}",
        shape.name()
    );
}

fn config() -> EditorConfig {
    EditorConfig::from_sizing(&EditorSizing {
        node_min_width: 160.0,
        node_header_height: 28.0,
        node_row_height: 28.0,
        port_radius: 6.0,
        port_hit_radius: 14.0,
        wire_width: 2.0,
        wire_hit_tolerance: 8.0,
        grid_step: 24.0,
    })
}

fn limits(nodes: usize) -> GraphLimits {
    GraphLimits {
        max_nodes: nodes.max(1) * 2,
        max_inputs_per_node: 16,
        max_params_per_node: 16,
        max_outputs: 8,
        max_identifier_bytes: 64,
        max_text_bytes: 1024,
    }
}

/// Everything the area "Design" would hold for one graph.
struct World {
    doc: GraphDoc,
    catalog: PortCatalog,
    cache: GeometryCache,
    state: EditorState,
    config: EditorConfig,
    limits: GraphLimits,
    annotations: Annotations,
    texts: CanvasTexts,
    settings: ViewSettings,
    decor: CanvasDecor,
    /// What the canvas counted in the last frame.
    stats: CanvasStats,
}

impl World {
    fn show(&mut self, ui: &mut egui::Ui) {
        let output = GraphCanvas {
            doc: &self.doc,
            cache: &mut self.cache,
            state: &mut self.state,
            catalog: &self.catalog,
            annotations: Some(&self.annotations),
            catalog_texts: &self.texts,
            config: &self.config,
            limits: &self.limits,
            settings: &self.settings,
            decor: &self.decor,
        }
        .show(ui);
        self.stats = output.stats;
    }
}

/// A shape at every output, as the core would report it, so that wires carry labels.
fn annotations_of(doc: &GraphDoc) -> Annotations {
    let mut annotations = Annotations::new(doc.stamp());
    let shape = TensorType {
        dtype: DType::F32,
        shape: vec![
            Dim::Symbol("batch".to_owned()),
            Dim::Symbol("seq".to_owned()),
            Dim::Fixed(64),
        ],
    };
    for wire in doc.wires() {
        annotations.port_types.insert(wire.from, shape.clone());
    }
    annotations
}

/// Runs `work` `runs` times (at least once) and returns the times and the last result.
fn timed<T>(runs: usize, mut work: impl FnMut() -> T) -> (Vec<f64>, T) {
    let mut samples = Vec::with_capacity(runs);
    let mut once = || {
        let started = Instant::now();
        let value = work();
        (millis(started.elapsed()), value)
    };
    let (time, mut last) = once();
    samples.push(time);
    for _ in 1..runs {
        let (time, value) = once();
        samples.push(time);
        last = value;
    }
    (samples, last)
}

/// Builds the graph, measures arranging, the geometry and hit tests, and returns the world.
fn prepare(shape: GraphShape, nodes: usize) -> Result<World, String> {
    let synthetic = shaped_graph(shape, nodes, SEED);
    let config = config();
    let spacing = LayoutSpacing::default();
    let runs = if nodes >= 5000 { 3 } else { 5 };
    let (mut samples, places) = timed(runs, || {
        auto_layout(
            &synthetic.graph,
            &synthetic.catalog,
            &config.metrics,
            &spacing,
        )
    });
    report("layout", shape, nodes, "", &mut samples);
    let mut layout = GraphLayout::empty();
    layout.positions = places
        .into_iter()
        .map(|(id, at)| (id, at.to_array()))
        .collect();
    let (doc, _) = GraphDoc::new(synthetic.graph, layout).map_err(|error| error.to_string())?;
    let catalog = synthetic.catalog;
    let (mut samples, cache) = timed(runs, || {
        let mut fresh = GeometryCache::new(config.metrics, DEFAULT_CELL);
        fresh.sync(&doc, &catalog);
        fresh
    });
    report("cache", shape, nodes, "", &mut samples);
    let bounds = cache.content_bounds().unwrap_or_default();
    let mut generator = Generator::new(SEED);
    let points: Vec<CanvasPoint> = (0..HITS)
        .map(|_| {
            CanvasPoint::new(
                generator.uniform(bounds.min.x, bounds.max.x),
                generator.uniform(bounds.min.y, bounds.max.y),
            )
        })
        .collect();
    let (mut samples, ()) = timed(runs, || {
        for point in &points {
            black_box(cache.hit_test(*point, 4.0));
        }
    });
    report("hit x100000", shape, nodes, "", &mut samples);
    let flow = FlowDirection::TopToBottom;
    let mut samples = Vec::with_capacity(runs);
    let mut moved = 0;
    for _ in 0..runs {
        let (mut arranged, mut geometry) = (doc.clone(), cache.clone());
        let started = Instant::now();
        let planned = arrange(&arranged, &catalog, &config, &geometry, flow)
            .map_err(|error| error.to_string())?;
        if let Some(planned) = planned {
            arranged
                .apply(&planned.edit)
                .map_err(|error| error.to_string())?;
            if let EditLabel::MoveNodes { count } = planned.label {
                moved = count;
            }
        }
        geometry.set_metrics(metrics_for(flow, &config.metrics));
        geometry.sync(&arranged, &catalog);
        samples.push(millis(started.elapsed()));
        black_box(geometry);
    }
    let moved = format!(", \"moved\": {moved}");
    report("arrange", shape, nodes, &moved, &mut samples);
    let (mut starts, mut runs_off, mut installs) = (Vec::new(), Vec::new(), Vec::new());
    for _ in 0..runs {
        let (mut arranged, mut geometry) = (doc.clone(), cache.clone());
        let started = Instant::now();
        let job = LayoutJob::arrange(&arranged, &catalog, &config, &geometry, flow);
        starts.push(millis(started.elapsed()));
        let started = Instant::now();
        let prepared = job.run().map_err(|error| error.to_string())?;
        runs_off.push(millis(started.elapsed()));
        let started = Instant::now();
        let installed = prepared.install(&mut arranged, &mut geometry);
        installs.push(millis(started.elapsed()));
        // The host frees what was replaced on its worker.
        black_box((installed, arranged, geometry));
    }
    report("arrange job: start in frame", shape, nodes, "", &mut starts);
    report(
        "arrange job: run on worker",
        shape,
        nodes,
        "",
        &mut runs_off,
    );
    report(
        "arrange job: install in frame",
        shape,
        nodes,
        "",
        &mut installs,
    );
    let texts = CanvasTexts::builtin(Language::En).map_err(|error| error.to_string())?;
    let annotations = annotations_of(&doc);
    Ok(World {
        doc,
        catalog,
        cache,
        state: EditorState::new(ViewTransform::default()),
        config,
        limits: limits(nodes),
        annotations,
        texts,
        settings: ViewSettings::default(),
        decor: CanvasDecor::default(),
        stats: CanvasStats::default(),
    })
}

fn viewport() -> ScreenRect {
    ScreenRect::from_corners(
        ScreenPoint::new(0.0, 0.0),
        ScreenPoint::new(WINDOW[0], WINDOW[1]),
    )
}

fn raw_input(events: Vec<Event>) -> RawInput {
    RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::from(WINDOW))),
        events,
        ..RawInput::default()
    }
}

fn wheel(delta: Vec2) -> Event {
    Event::MouseWheel {
        unit: MouseWheelUnit::Point,
        delta,
        phase: egui::TouchPhase::Move,
        source: MouseWheelSource::Unknown,
        modifiers: egui::Modifiers::NONE,
    }
}

/// One frame: the egui pass with the canvas, then the tessellation of its shapes.
fn frame(ctx: &Context, world: &mut World, events: Vec<Event>) -> (f64, f64) {
    let started = Instant::now();
    let output = ctx.run_ui(raw_input(events), |ui| world.show(ui));
    let pass = started.elapsed();
    let started = Instant::now();
    black_box(ctx.tessellate(output.shapes, output.pixels_per_point));
    (millis(pass), millis(started.elapsed()))
}

#[derive(Clone, Copy, PartialEq)]
enum Scenario {
    Pan,
    Fit,
    Idle,
}

impl Scenario {
    fn name(self) -> &'static str {
        match self {
            Self::Pan => "pan",
            Self::Fit => "fit",
            Self::Idle => "idle",
        }
    }
}

fn context() -> Result<Context, String> {
    let tokens = DesignTokens::builtin().map_err(|error| error.to_string())?;
    let ctx = Context::default();
    let settings = ThemeSettings {
        reduce_motion: true,
        ..ThemeSettings::new(ThemeKind::Dark, Scale::default())
    };
    apply_theme_settings(&ctx, &tokens, &settings);
    Ok(ctx)
}

fn frames(
    world: &mut World,
    scenario: Scenario,
    accessible: bool,
    options: &Options,
) -> Result<(Vec<f64>, Vec<f64>), String> {
    let ctx = context()?;
    if accessible {
        ctx.enable_accesskit();
    } else {
        ctx.disable_accesskit();
    }
    let content = world.cache.content_bounds().unwrap_or_default();
    let middle = content.center();
    let (margin, range) = (world.config.fit_margin, world.config.zoom);
    let zoom = match scenario {
        Scenario::Fit => ViewTransform::fit(content, middle, viewport(), margin, range).zoom,
        Scenario::Pan | Scenario::Idle => 1.0,
    };
    // Always the middle of the graph, where the most nodes are in sight.
    world.state = EditorState::new(ViewTransform {
        pan: ScreenVec::new(
            WINDOW[0] / 2.0 - middle.x * zoom,
            WINDOW[1] / 2.0 - middle.y * zoom,
        ),
        zoom,
    });
    let middle = Pos2::new(WINDOW[0] / 2.0, WINDOW[1] / 2.0);
    for _ in 0..5 {
        frame(&ctx, world, vec![Event::PointerMoved(middle)]);
    }
    let started = Instant::now();
    let (mut passes, mut tessellations) = (Vec::new(), Vec::new());
    let step = if scenario == Scenario::Fit { 2.0 } else { 8.0 };
    for index in 0..options.frames {
        if index >= 20 && started.elapsed() > options.budget {
            break;
        }
        let back = (index / 150) % 2 == 1;
        let delta = Vec2::new(if back { step } else { -step }, 0.0);
        let events = match scenario {
            Scenario::Idle => Vec::new(),
            Scenario::Pan | Scenario::Fit => vec![wheel(delta)],
        };
        let (pass, tessellation) = frame(&ctx, world, events);
        passes.push(pass);
        tessellations.push(tessellation);
    }
    Ok((passes, tessellations))
}

fn measure(shape: GraphShape, nodes: usize, options: &Options) -> Result<(), String> {
    let mut world = prepare(shape, nodes)?;
    for scenario in [Scenario::Pan, Scenario::Fit, Scenario::Idle] {
        for accessible in [false, true] {
            let (mut passes, mut tessellations) =
                frames(&mut world, scenario, accessible, options)?;
            let totals: Vec<f64> = passes
                .iter()
                .zip(&tessellations)
                .map(|(pass, tessellation)| pass + tessellation)
                .collect();
            let (pass, _, _) = stats(&mut passes);
            let (tessellation, _, _) = stats(&mut tessellations);
            let extra = format!(
                ", \"a11y\": {accessible}, \"zoom\": {:.3}, \"pass_median_ms\": {pass:.3}, \"tessellate_median_ms\": {tessellation:.3}, \"nodes_drawn\": {}, \"a11y_elements\": {}",
                world.state.view.zoom, world.stats.nodes_drawn, world.stats.a11y_elements
            );
            report(scenario.name(), shape, nodes, &extra, &mut totals.clone());
        }
    }
    Ok(())
}

fn hold(nodes: usize) -> Result<(), String> {
    let mut world = prepare(GraphShape::Dense, nodes)?;
    let ctx = context()?;
    ctx.enable_accesskit();
    let started = Instant::now();
    println!(
        "{{\"case\": \"hold\", \"nodes\": {nodes}, \"pid\": {}}}",
        std::process::id()
    );
    while started.elapsed() < Duration::from_secs(10) {
        frame(&ctx, &mut world, vec![wheel(Vec2::new(1.0, 0.0))]);
    }
    Ok(())
}

fn main() {
    let result = Options::parse().and_then(|options| {
        for &nodes in &options.sizes {
            for &shape in &options.shapes {
                measure(shape, nodes, &options)?;
            }
        }
        match options.hold {
            Some(nodes) => hold(nodes),
            None => Ok(()),
        }
    });
    if let Err(error) = result {
        eprintln!("canvas_bench: {error}");
        std::process::exit(1);
    }
}
