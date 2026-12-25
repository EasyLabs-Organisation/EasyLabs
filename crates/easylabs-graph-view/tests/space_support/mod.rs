//! Fixtures of the view in space: an app that shows a document in the view, a small
//! transformer with groups and shapes, and large synthetic graphs.
#![allow(dead_code)]

use crate::common::{annotated, port, sample_doc, specs};
use easylabs_api::{BlockKind, BlockSpec, InputSpec, OutputSpec};
use easylabs_egui_kit::testing::harness_with_theme;
use easylabs_graph_model::space::OrbitCamera;
use easylabs_graph_model::testing::{GraphShape, shaped_graph};
use easylabs_graph_model::{
    Annotations, Edit, EditorState, GraphDoc, GraphLayout, NodeGroup, PortCatalog, ScreenVec,
    ViewTransform,
};
use easylabs_graph_view::{BlockLook, BlockTag, CanvasDecor, CanvasTexts, SpaceOutput, SpaceView};
use easylabs_ir::{BlockId, DType, Dim, Graph, Language, Node, NodeId, PortRef, TensorType};
use easylabs_theme::{Scale, ThemeKind};
use egui::{Pos2, Ui, Vec2};
use egui_kittest::Harness;
use std::collections::BTreeMap;

/// The size of the test window.
pub const SIZE: [f32; 2] = [960.0, 620.0];

/// Everything the area would hold for the view: the document, the session, the camera.
pub struct SpaceApp {
    pub doc: GraphDoc,
    pub catalog: PortCatalog,
    pub annotations: Option<Annotations>,
    pub state: EditorState,
    pub camera: OrbitCamera,
    pub texts: CanvasTexts,
    pub decor: CanvasDecor,
    pub outputs: Vec<SpaceOutput>,
    /// Buttons before and after the view, to walk in and out with Tab.
    pub with_neighbours: bool,
}

impl SpaceApp {
    pub fn new(doc: GraphDoc, catalog: PortCatalog, language: Language) -> Self {
        Self {
            doc,
            catalog,
            annotations: None,
            state: EditorState::new(ViewTransform {
                pan: ScreenVec::new(0.0, 0.0),
                zoom: 1.0,
            }),
            camera: OrbitCamera::default(),
            texts: CanvasTexts::builtin(language).expect("the built-in texts load"),
            decor: CanvasDecor::default(),
            outputs: Vec::new(),
            with_neighbours: false,
        }
    }

    /// The small sample of the canvas tests, with its shapes.
    pub fn small(language: Language) -> Self {
        let doc = sample_doc();
        let mut app = Self::new(doc, PortCatalog::from_specs(&specs()), language);
        let mut annotations = annotated(app.doc.stamp());
        annotations.node_problems.clear();
        annotations.port_problems.clear();
        app.annotations = Some(annotations);
        app.decor.looks = BTreeMap::from([
            (BlockId::new("std.input_ids"), look(0)),
            (BlockId::new("std.embedding"), look(1)),
            (BlockId::new("std.linear"), look(2)),
            (BlockId::new("std.relu"), look(3)),
        ]);
        app
    }

    /// A small transformer (see [`transformer_doc`]) with the shapes a check gives.
    pub fn transformer(language: Language) -> Self {
        let (doc, catalog, annotations, decor) = transformer_doc();
        let mut app = Self::new(doc, catalog, language);
        app.annotations = Some(annotations);
        app.decor = decor;
        app
    }

    /// A synthetic graph of `nodes` nodes wired as `shape`, without a check.
    pub fn large(shape: GraphShape, nodes: usize, language: Language) -> Self {
        let built = shaped_graph(shape, nodes, 7);
        let (doc, _) = GraphDoc::new(built.graph, built.layout).expect("valid");
        Self::new(doc, built.catalog, language)
    }

    pub fn show(&mut self, ui: &mut Ui) {
        if self.with_neighbours {
            let _ = ui.button("Before");
            let size = Vec2::new(ui.available_width(), ui.available_height() - 48.0);
            ui.allocate_ui(size, |ui| self.show_view(ui));
            let _ = ui.button("After");
        } else {
            self.show_view(ui);
        }
    }

    fn show_view(&mut self, ui: &mut Ui) {
        let output = SpaceView {
            doc: &self.doc,
            catalog: &self.catalog,
            annotations: self.annotations.as_ref(),
            state: &mut self.state,
            camera: &mut self.camera,
            texts: &self.texts,
            decor: &self.decor,
        }
        .show(ui);
        self.outputs.push(output);
    }

    pub fn last(&self) -> &SpaceOutput {
        self.outputs.last().expect("the view was shown")
    }

    /// The middle of the drawn box of `node`.
    pub fn box_center(&self, node: &str) -> Pos2 {
        self.last()
            .box_of(&NodeId::new(node))
            .expect("the box is drawn")
            .center()
    }
}

fn look(category: usize) -> BlockLook {
    BlockLook {
        tag: BlockTag::Rust,
        category,
    }
}

/// A harness of [`SIZE`] in the theme `kind` that shows `app`, after its first frames.
pub fn space_harness(kind: ThemeKind, app: SpaceApp) -> Harness<'static, SpaceApp> {
    let mut harness = harness_with_theme(
        kind,
        Scale::default(),
        SIZE,
        app,
        |ui, app: &mut SpaceApp| {
            app.show(ui);
        },
    );
    harness.run();
    harness
}

fn node(id: &str, block: &str, inputs: &[(&str, &str)]) -> Node {
    Node {
        id: NodeId::new(id),
        block: BlockId::new(block),
        inputs: inputs
            .iter()
            .map(|(input, source)| ((*input).to_owned(), port(source, "out")))
            .collect(),
        params: BTreeMap::new(),
    }
}

fn spec(id: &str, title: &str, inputs: &[&str]) -> BlockSpec {
    BlockSpec {
        inputs: inputs
            .iter()
            .map(|input| InputSpec::wired(input, "Input."))
            .collect(),
        outputs: vec![OutputSpec::new("out", "Output.")],
        ..BlockSpec::native(id, BlockKind::Layer, title, "A block of the test.")
    }
}

/// A transformer of two blocks, as the engine's example of a tiny transformer block is
/// built: token ids, embedding, positions, two blocks of (norm, attention, residual add,
/// norm, feed-forward, residual add), a final norm and a head over 256 tokens. Each block
/// is a group, both lie in the group "Transformer". Shapes as a check of a model of width
/// 64 gives them.
pub fn transformer_doc() -> (GraphDoc, PortCatalog, Annotations, CanvasDecor) {
    let mut nodes = vec![
        node("ids", "std.input_ids", &[]),
        node("emb", "std.embedding", &[("x", "ids")]),
        node("pos", "std.position", &[("x", "emb")]),
    ];
    let mut before = "pos".to_owned();
    let mut blocks = Vec::new();
    for block in 1..=2 {
        let name = |part: &str| format!("{part}{block}");
        let (ln1, attn, res1, ln2, ffn, res2) = (
            name("ln_a"),
            name("attn"),
            name("res_a"),
            name("ln_b"),
            name("ffn"),
            name("res_b"),
        );
        nodes.push(node(&ln1, "std.layernorm", &[("x", &before)]));
        nodes.push(node(&attn, "std.attention", &[("x", &ln1)]));
        nodes.push(node(&res1, "std.add", &[("a", &before), ("b", &attn)]));
        nodes.push(node(&ln2, "std.layernorm", &[("x", &res1)]));
        nodes.push(node(&ffn, "std.ffn", &[("x", &ln2)]));
        nodes.push(node(&res2, "std.add", &[("a", &res1), ("b", &ffn)]));
        blocks.push([ln1, attn, res1, ln2, ffn, res2.clone()]);
        before = res2;
    }
    nodes.push(node("ln_f", "std.layernorm", &[("x", &before)]));
    nodes.push(node("head", "std.head", &[("x", "ln_f")]));
    let graph = Graph {
        schema_version: easylabs_ir::SCHEMA_VERSION,
        name: "tiny-transformer".to_owned(),
        nodes,
        outputs: vec![port("head", "out")],
    };
    let (mut doc, _) = GraphDoc::new(graph, GraphLayout::empty()).expect("valid");
    let mut groups = vec![NodeGroup::new("transformer", "Transformer", [])];
    for (index, members) in blocks.iter().enumerate() {
        let mut group = NodeGroup::new(
            format!("block{}", index + 1),
            format!("Block {}", index + 1),
            members.iter().map(NodeId::new),
        );
        group.parent = Some("transformer".to_owned());
        groups.push(group);
    }
    // The document wants every group to hold a node of its own: the outer group holds the
    // final norm.
    groups[0].members = [NodeId::new("ln_f")].into_iter().collect();
    doc.apply(&Edit::SetGroups {
        before: Vec::new(),
        after: groups,
    })
    .expect("the groups fit");
    let catalog = PortCatalog::from_specs(&[
        spec("std.input_ids", "Token ids", &[]),
        spec("std.embedding", "Embedding", &["x"]),
        spec("std.position", "Positions", &["x"]),
        spec("std.layernorm", "Layer norm", &["x"]),
        spec("std.attention", "Attention", &["x"]),
        spec("std.add", "Add", &["a", "b"]),
        spec("std.ffn", "Feed-forward", &["x"]),
        spec("std.head", "Head", &["x"]),
    ]);
    let mut annotations = Annotations::new(doc.stamp());
    let symbolic = |name: &str| Dim::Symbol(name.to_owned());
    for node in &doc.graph().nodes {
        let shape = match node.block.as_str() {
            "std.input_ids" => TensorType {
                dtype: DType::I64,
                shape: vec![symbolic("batch"), Dim::Fixed(16)],
            },
            "std.head" => TensorType {
                dtype: DType::F32,
                shape: vec![symbolic("batch"), Dim::Fixed(16), Dim::Fixed(256)],
            },
            _ => TensorType {
                dtype: DType::F32,
                shape: vec![symbolic("batch"), Dim::Fixed(16), Dim::Fixed(64)],
            },
        };
        annotations
            .port_types
            .insert(port(node.id.as_str(), "out"), shape);
    }
    let category = |block: &str| match block {
        "std.input_ids" | "std.position" => 0,
        "std.embedding" | "std.head" => 1,
        "std.layernorm" => 2,
        "std.attention" => 3,
        _ => 4,
    };
    let decor = CanvasDecor {
        looks: [
            "std.input_ids",
            "std.embedding",
            "std.position",
            "std.layernorm",
            "std.attention",
            "std.add",
            "std.ffn",
            "std.head",
        ]
        .into_iter()
        .map(|block| (BlockId::new(block), look(category(block))))
        .collect(),
        ..CanvasDecor::default()
    };
    (doc, catalog, annotations, decor)
}

/// The shape `f32[batch, 32]`.
pub fn small_shape() -> TensorType {
    TensorType {
        dtype: DType::F32,
        shape: vec![Dim::Symbol("batch".to_owned()), Dim::Fixed(32)],
    }
}

/// A reference to the output `out` of `node`.
pub fn out(node: &str) -> PortRef {
    port(node, "out")
}
