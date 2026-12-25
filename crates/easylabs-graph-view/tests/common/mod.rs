//! Shared fixtures: a small graph, an app that shows it on the canvas and commits what the
//! canvas hands back, and helpers to find things on the screen.
#![allow(dead_code)]

use easylabs_api::{BlockKind, BlockSpec, InputSpec, OutputSpec, ParamKind, ParamSpec};
use easylabs_egui_kit::testing::harness_with_theme;
use easylabs_graph_model::{
    Annotations, CanvasPoint, DocStamp, EditorConfig, EditorSizing, EditorState, GeometryCache,
    GraphDoc, GraphLayout, History, Msg, PortCatalog, ProblemRef, ViewTransform,
};
use easylabs_graph_model::{DEFAULT_CELL, ScreenVec};
use easylabs_graph_view::{CanvasDecor, CanvasOutput, CanvasTexts, GraphCanvas, ViewSettings};
use easylabs_ir::{
    BlockId, DType, Dim, Graph, GraphLimits, Language, Node, NodeId, ParamValue, PortRef,
    TensorType,
};
use easylabs_theme::{Scale, ThemeKind};
use egui::{Pos2, Rect, Shape, Ui, Vec2};
use egui_kittest::Harness;

/// The size of the test window.
pub const SIZE: [f32; 2] = [1000.0, 600.0];

pub fn limits() -> GraphLimits {
    GraphLimits {
        max_nodes: 64,
        max_inputs_per_node: 16,
        max_params_per_node: 16,
        max_outputs: 8,
        max_identifier_bytes: 64,
        max_text_bytes: 1024,
    }
}

pub fn specs() -> Vec<BlockSpec> {
    vec![
        BlockSpec {
            inputs: vec![InputSpec::fed("ids", "Token ids from the data.")],
            outputs: vec![OutputSpec::new("out", "The ids.")],
            ..BlockSpec::native("std.input_ids", BlockKind::Layer, "Input ids", "Reads ids.")
        },
        BlockSpec {
            params: vec![ParamSpec::required("dim", ParamKind::Int, "Width.")],
            inputs: vec![InputSpec::wired("x", "Ids.")],
            outputs: vec![OutputSpec::new("out", "Vectors.")],
            ..BlockSpec::native("std.embedding", BlockKind::Layer, "Embedding", "Looks up.")
        },
        BlockSpec {
            params: vec![ParamSpec::required("dim", ParamKind::Int, "Width.")],
            inputs: vec![InputSpec::wired("x", "Input.")],
            outputs: vec![OutputSpec::new("out", "Output.")],
            ..BlockSpec::native("std.linear", BlockKind::Layer, "Linear", "Multiplies.")
        },
        BlockSpec {
            inputs: vec![InputSpec::wired("x", "Input.")],
            outputs: vec![OutputSpec::new("out", "Output.")],
            ..BlockSpec::native("std.relu", BlockKind::Layer, "ReLU", "Clips.")
        },
    ]
}

pub fn port(node: &str, port: &str) -> PortRef {
    PortRef {
        node: NodeId::new(node),
        port: port.to_owned(),
    }
}

fn node(id: &str, block: &str, inputs: &[(&str, PortRef)], params: &[(&str, i64)]) -> Node {
    Node {
        id: NodeId::new(id),
        block: BlockId::new(block),
        inputs: inputs
            .iter()
            .map(|(name, source)| ((*name).to_owned(), source.clone()))
            .collect(),
        params: params
            .iter()
            .map(|(name, value)| ((*name).to_owned(), ParamValue::Int(*value)))
            .collect(),
    }
}

/// `input_ids_1 -> embedding_1 -> linear_1`, graph output `linear_1.out`, and `relu_1`
/// below with its input open.
pub fn sample_graph() -> Graph {
    Graph {
        schema_version: 1,
        name: "sample".to_owned(),
        nodes: vec![
            node("input_ids_1", "std.input_ids", &[], &[]),
            node(
                "embedding_1",
                "std.embedding",
                &[("x", port("input_ids_1", "out"))],
                &[("dim", 32)],
            ),
            node(
                "linear_1",
                "std.linear",
                &[("x", port("embedding_1", "out"))],
                &[("dim", 8)],
            ),
            node("relu_1", "std.relu", &[], &[]),
        ],
        outputs: vec![port("linear_1", "out")],
    }
}

pub fn sample_layout() -> GraphLayout {
    let mut layout = GraphLayout::empty();
    for (id, place) in [
        ("input_ids_1", [0.0, 40.0]),
        ("embedding_1", [260.0, 40.0]),
        ("linear_1", [520.0, 40.0]),
        ("relu_1", [520.0, 220.0]),
    ] {
        layout.positions.insert(NodeId::new(id), place);
    }
    layout
}

pub fn sample_doc() -> GraphDoc {
    let (doc, report) =
        GraphDoc::new(sample_graph(), sample_layout()).expect("the sample is a valid document");
    assert!(report.dropped.is_empty() && report.unplaced.is_empty());
    doc
}

/// The sizes of the built-in design values.
pub fn config() -> EditorConfig {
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

pub fn shape() -> TensorType {
    TensorType {
        dtype: DType::F32,
        shape: vec![
            Dim::Symbol("batch".to_owned()),
            Dim::Symbol("seq".to_owned()),
            Dim::Fixed(32),
        ],
    }
}

/// The text of the test problem, added to the texts of the canvas.
pub const EXTRA_TEXTS_EN: &str = r#""test.what" = "The shapes do not fit""#;

/// Shapes at every output and one problem at `linear_1` and its input `x`.
pub fn annotated(stamp: DocStamp) -> Annotations {
    let mut annotations = Annotations::new(stamp);
    for (node, port_name) in [
        ("input_ids_1", "out"),
        ("embedding_1", "out"),
        ("linear_1", "out"),
    ] {
        let mut found = shape();
        if node == "input_ids_1" {
            found.dtype = DType::I64;
            found.shape.pop();
        }
        annotations.port_types.insert(port(node, port_name), found);
    }
    let problem = ProblemRef {
        index: 0,
        code: "EL-API-232".to_owned(),
        what: Msg::new("test.what"),
    };
    annotations
        .node_problems
        .insert(NodeId::new("linear_1"), vec![problem.clone()]);
    annotations.port_problems.insert(
        easylabs_graph_model::PortAddr::Input {
            node: NodeId::new("linear_1"),
            input: "x".to_owned(),
        },
        vec![problem],
    );
    annotations
}

/// Everything the area "Design" would hold: the document and its history, the editing
/// session, and what it hands the canvas.
pub struct App {
    pub doc: GraphDoc,
    pub catalog: PortCatalog,
    pub cache: GeometryCache,
    pub state: EditorState,
    pub history: History,
    pub config: EditorConfig,
    pub limits: GraphLimits,
    pub annotations: Option<Annotations>,
    pub texts: CanvasTexts,
    pub settings: ViewSettings,
    pub decor: CanvasDecor,
    /// What the canvas handed back, frame by frame.
    pub outputs: Vec<CanvasOutput>,
    /// Buttons before and after the canvas, to walk in and out with Tab.
    pub with_neighbours: bool,
}

impl App {
    pub fn new() -> Self {
        Self::with_doc(sample_doc())
    }

    pub fn with_doc(doc: GraphDoc) -> Self {
        let config = config();
        let texts = CanvasTexts::builtin(Language::En)
            .and_then(|texts| texts.with_source(EXTRA_TEXTS_EN))
            .expect("the built-in texts load");
        Self {
            doc,
            catalog: PortCatalog::from_specs(&specs()),
            cache: GeometryCache::new(config.metrics, DEFAULT_CELL),
            state: EditorState::new(ViewTransform {
                pan: ScreenVec::new(60.0, 80.0),
                zoom: 1.0,
            }),
            history: History::new(config.history_limit),
            config,
            limits: limits(),
            annotations: None,
            texts,
            settings: ViewSettings::default(),
            decor: CanvasDecor::default(),
            outputs: Vec::new(),
            with_neighbours: false,
        }
    }

    /// Draws the canvas and commits its edits to the history, as the area does.
    pub fn show(&mut self, ui: &mut Ui) {
        if self.with_neighbours {
            let _ = ui.button("Before");
            let size = Vec2::new(ui.available_width(), ui.available_height() - 48.0);
            ui.allocate_ui(size, |ui| self.show_canvas(ui));
            let _ = ui.button("After");
        } else {
            self.show_canvas(ui);
        }
    }

    fn show_canvas(&mut self, ui: &mut Ui) {
        let output = GraphCanvas {
            doc: &self.doc,
            cache: &mut self.cache,
            state: &mut self.state,
            catalog: &self.catalog,
            annotations: self.annotations.as_ref(),
            catalog_texts: &self.texts,
            config: &self.config,
            limits: &self.limits,
            settings: &self.settings,
            decor: &self.decor,
        }
        .show(ui);
        for edit in output.edits.iter().cloned() {
            self.history
                .commit(&mut self.doc, edit)
                .expect("the canvas hands over edits that fit the document");
        }
        for request in &output.view_requests {
            let done = match request {
                easylabs_graph_view::ViewRequest::Undo => self.history.undo(&mut self.doc),
                easylabs_graph_view::ViewRequest::Redo => self.history.redo(&mut self.doc),
                easylabs_graph_view::ViewRequest::Find => continue,
            };
            done.expect("the history fits the document");
        }
        self.outputs.push(output);
    }

    /// The last output of the canvas.
    pub fn last(&self) -> &CanvasOutput {
        self.outputs.last().expect("the canvas was shown")
    }

    /// Every announcement so far, as keys.
    pub fn announced(&self) -> Vec<String> {
        self.outputs
            .iter()
            .flat_map(|output| output.announcements.iter())
            .map(|message| message.key.to_string())
            .collect()
    }

    /// Every request so far.
    pub fn requests(&self) -> Vec<easylabs_graph_model::CanvasRequest> {
        self.outputs
            .iter()
            .flat_map(|output| output.requests.iter().cloned())
            .collect()
    }

    /// Where a canvas point is drawn in the window.
    pub fn screen(&self, point: CanvasPoint) -> Pos2 {
        self.last().projection.to_display(point)
    }

    /// The rectangle a node is drawn in.
    pub fn node_rect(&self, id: &str) -> Rect {
        let shape = self
            .cache
            .node(&NodeId::new(id))
            .expect("the node has a place");
        self.last().projection.rect_to_display(shape.rect)
    }

    /// The middle of a node's title bar on the screen.
    pub fn node_header(&self, id: &str) -> Pos2 {
        let shape = self
            .cache
            .node(&NodeId::new(id))
            .expect("the node has a place");
        self.screen(shape.header.center())
    }

    pub fn input_at(&self, id: &str, input: &str) -> Pos2 {
        let at = self
            .cache
            .node(&NodeId::new(id))
            .and_then(|shape| shape.input(input))
            .expect("the input is drawn");
        self.screen(at)
    }

    pub fn output_at(&self, id: &str, output: &str) -> Pos2 {
        let at = self
            .cache
            .node(&NodeId::new(id))
            .and_then(|shape| shape.output(output))
            .expect("the output is drawn");
        self.screen(at)
    }
}

impl Default for App {
    fn default() -> Self {
        Self::new()
    }
}

/// A harness of [`SIZE`] in the dark theme that shows `app`, after one frame.
pub fn harness(app: App) -> Harness<'static, App> {
    harness_in(ThemeKind::Dark, app)
}

/// Like [`harness`], in the theme `kind`.
pub fn harness_in(kind: ThemeKind, app: App) -> Harness<'static, App> {
    let mut harness = harness_with_theme(kind, Scale::default(), SIZE, app, |ui, app: &mut App| {
        app.show(ui);
    });
    harness.run();
    harness
}

pub fn none() -> egui::Modifiers {
    egui::Modifiers::NONE
}

/// A press and release of the primary button at `at`, each in its own frame.
pub fn click(harness: &mut Harness<'_, App>, at: Pos2, modifiers: egui::Modifiers) {
    harness.hover_at(at);
    button(harness, at, true, modifiers);
    button(harness, at, false, modifiers);
    harness.run();
}

/// A drag of the primary button from `from` to `to` in `steps` moves.
pub fn drag(harness: &mut Harness<'_, App>, from: Pos2, to: Pos2, steps: usize) {
    harness.hover_at(from);
    button(harness, from, true, none());
    for step in 1..=steps {
        let t = step as f32 / steps as f32;
        harness.hover_at(from + (to - from) * t);
    }
    button(harness, to, false, none());
    harness.run();
}

pub fn button(harness: &mut Harness<'_, App>, at: Pos2, pressed: bool, modifiers: egui::Modifiers) {
    harness.event(egui::Event::PointerButton {
        pos: at,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers,
    });
}

pub fn id(name: &str) -> NodeId {
    NodeId::new(name)
}

/// Every shape the last frame drew, without the ones that only hold others.
pub fn drawn_shapes(harness: &Harness<'_, App>) -> Vec<Shape> {
    fn collect(shape: &Shape, found: &mut Vec<Shape>) {
        if let Shape::Vec(shapes) = shape {
            for inner in shapes {
                collect(inner, found);
            }
        } else {
            found.push(shape.clone());
        }
    }
    let mut found = Vec::new();
    for clipped in &harness.output().shapes {
        collect(&clipped.shape, &mut found);
    }
    found
}

/// The texts of the last frame and where they stand.
pub fn drawn_texts(harness: &Harness<'_, App>) -> Vec<(String, Rect)> {
    drawn_shapes(harness)
        .iter()
        .filter_map(|shape| match shape {
            Shape::Text(text) => Some((
                text.galley.text().to_owned(),
                Rect::from_min_size(text.pos, text.galley.size()),
            )),
            _ => None,
        })
        .collect()
}
