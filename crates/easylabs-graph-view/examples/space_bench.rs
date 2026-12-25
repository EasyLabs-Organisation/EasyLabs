//! Measures the view of the graph in space on large graphs.
//!
//! For graphs of three shapes (a chain, 32 chains side by side, densely wired) and several
//! sizes, every node with a shape so that heights differ, it measures:
//!
//! - `layout`: placing the whole graph in space ([`SpaceLayout::build`]), done once per
//!   change of the document,
//! - `frame_build`: what is drawn and in which order ([`SpaceFrame::build`]), fitted,
//! - `frame`: whole frames of a 1280×800 window without a renderer: the egui pass with the
//!   view plus the tessellation of its shapes, the camera turned by 2° before every frame
//!   (so nothing can be kept from the frame before), the layout kept as in the program.
//!
//! Every case prints one JSON line with the median, the 95th percentile and the worst value
//! in milliseconds, and for frames the boxes drawn. Run in release under the build cap:
//!
//! ```text
//! run --release --locked --offline -p easylabs-graph-view --example space_bench
//! ```
//!
//! Arguments narrow the run: `--sizes 1000,10000`, `--frames 100`.

use easylabs_egui_kit::{ThemeSettings, apply_theme_settings};
use easylabs_graph_model::space::{BOX_LIMIT, OrbitCamera, SpaceFrame, SpaceLayout, WIRE_LIMIT};
use easylabs_graph_model::testing::{GraphShape, shaped_graph};
use easylabs_graph_model::{
    Annotations, EditorState, GraphDoc, PortCatalog, ScreenPoint, ScreenRect, ScreenVec,
    ViewTransform,
};
use easylabs_graph_view::{CanvasDecor, CanvasTexts, SpaceView};
use easylabs_ir::{DType, Dim, Language, PortRef, TensorType};
use easylabs_theme::{DesignTokens, Scale, ThemeKind};
use egui::{Context, Pos2, RawInput, Rect, Vec2};
use std::hint::black_box;
use std::time::{Duration, Instant};

const WINDOW: [f32; 2] = [1280.0, 800.0];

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

/// Everything the area holds for the view.
struct World {
    doc: GraphDoc,
    catalog: PortCatalog,
    annotations: Annotations,
    state: EditorState,
    camera: OrbitCamera,
    texts: CanvasTexts,
    decor: CanvasDecor,
    shown: usize,
}

impl World {
    fn new(shape: GraphShape, nodes: usize) -> Result<Self, String> {
        let built = shaped_graph(shape, nodes, 2026);
        let (doc, _) =
            GraphDoc::new(built.graph, built.layout).map_err(|error| error.to_string())?;
        let mut annotations = Annotations::new(doc.stamp());
        for (index, node) in doc.graph().nodes.iter().enumerate() {
            annotations.port_types.insert(
                PortRef {
                    node: node.id.clone(),
                    port: "out".to_owned(),
                },
                TensorType {
                    dtype: DType::F32,
                    shape: vec![
                        Dim::Symbol("batch".to_owned()),
                        Dim::Fixed(1 << (index % 12)),
                    ],
                },
            );
        }
        Ok(Self {
            doc,
            catalog: built.catalog,
            annotations,
            state: EditorState::new(ViewTransform {
                pan: ScreenVec::new(0.0, 0.0),
                zoom: 1.0,
            }),
            camera: OrbitCamera::default(),
            texts: CanvasTexts::builtin(Language::En).map_err(|error| error.to_string())?,
            decor: CanvasDecor::default(),
            shown: 0,
        })
    }

    fn show(&mut self, ui: &mut egui::Ui) {
        let output = SpaceView {
            doc: &self.doc,
            catalog: &self.catalog,
            annotations: Some(&self.annotations),
            state: &mut self.state,
            camera: &mut self.camera,
            texts: &self.texts,
            decor: &self.decor,
        }
        .show(ui);
        self.shown = output.shown;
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

fn raw_input() -> RawInput {
    RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::from(WINDOW))),
        ..RawInput::default()
    }
}

fn measure(shape: GraphShape, nodes: usize, frames: usize) -> Result<(), String> {
    let mut world = World::new(shape, nodes)?;
    let mut samples = Vec::new();
    for _ in 0..10 {
        let started = Instant::now();
        black_box(SpaceLayout::build(
            &world.doc,
            &world.catalog,
            Some(&world.annotations),
        ));
        samples.push(millis(started.elapsed()));
    }
    report("layout", shape, nodes, "", &mut samples);

    let layout = SpaceLayout::build(&world.doc, &world.catalog, Some(&world.annotations));
    let viewport = ScreenRect::from_corners(
        ScreenPoint::new(0.0, 0.0),
        ScreenPoint::new(WINDOW[0], WINDOW[1]),
    );
    let mut camera = OrbitCamera::default();
    camera.fit(&layout, viewport);
    let mut samples = Vec::new();
    let mut shown = 0;
    for step in 0..frames {
        camera.turn(2.0 * step as f32);
        let started = Instant::now();
        let frame = SpaceFrame::build(
            &layout,
            &camera,
            viewport,
            &[],
            Some(nodes / 2),
            BOX_LIMIT,
            WIRE_LIMIT,
        );
        samples.push(millis(started.elapsed()));
        shown = frame.shown;
        black_box(frame);
    }
    report(
        "frame_build",
        shape,
        nodes,
        &format!(", \"boxes_drawn\": {shown}"),
        &mut samples,
    );

    let ctx = context()?;
    // The first frames lay out the graph and fit the camera.
    for _ in 0..3 {
        let output = ctx.run_ui(raw_input(), |ui| world.show(ui));
        black_box(ctx.tessellate(output.shapes, output.pixels_per_point));
    }
    let mut passes = Vec::new();
    let mut totals = Vec::new();
    for _ in 0..frames {
        world.camera.turn(2.0);
        let started = Instant::now();
        let output = ctx.run_ui(raw_input(), |ui| world.show(ui));
        let pass = started.elapsed();
        black_box(ctx.tessellate(output.shapes, output.pixels_per_point));
        passes.push(millis(pass));
        totals.push(millis(started.elapsed()));
    }
    let (pass, _, _) = stats(&mut passes);
    report(
        "frame",
        shape,
        nodes,
        &format!(
            ", \"pass_median_ms\": {pass:.3}, \"boxes_drawn\": {}",
            world.shown
        ),
        &mut totals,
    );
    Ok(())
}

fn main() -> Result<(), String> {
    let mut sizes = vec![1_000, 10_000];
    let mut frames = 100;
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        let value = args.next().ok_or_else(|| format!("{arg} needs a value"))?;
        match arg.as_str() {
            "--sizes" => {
                sizes = value
                    .split(',')
                    .map(|size| size.trim().parse().map_err(|_| format!("bad size {size}")))
                    .collect::<Result<_, _>>()?;
            }
            "--frames" => frames = value.parse().map_err(|_| format!("bad count {value}"))?,
            other => return Err(format!("unknown argument {other}")),
        }
    }
    for nodes in sizes {
        for shape in GraphShape::ALL {
            measure(shape, nodes, frames)?;
        }
    }
    Ok(())
}
