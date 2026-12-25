//! A bench for the editor logic: a document, its history and cache, and an `EditorState`
//! that is fed commands and pointer events like the drawing layer would.
#![allow(dead_code)]

use super::space::{config, synced_cache};
use super::{catalog, limits, port};
use easylabs_graph_model::{
    Annotations, CanvasPoint, DocStamp, EditorCommand, EditorConfig, EditorContext, EditorOutcome,
    EditorState, GeometryCache, GraphDoc, History, Modifiers, Msg, PointerButton, PointerEvent,
    PortCatalog, ScreenPoint, ScreenRect, ScreenVec, ViewTransform,
};
use easylabs_graph_model::{EditLabel, PortAddr, ProblemRef};
use easylabs_ir::{BlockId, DType, Dim, GraphLimits, NodeId, TensorType};

pub struct Bench {
    pub doc: GraphDoc,
    pub catalog: PortCatalog,
    pub cache: GeometryCache,
    pub config: EditorConfig,
    pub limits: GraphLimits,
    pub history: History,
    pub annotations: Option<Annotations>,
    pub state: EditorState,
    pub viewport: ScreenRect,
}

impl Bench {
    pub fn new(doc: GraphDoc) -> Self {
        let catalog = catalog();
        let cache = synced_cache(&doc, &catalog);
        let config = config();
        Self {
            history: History::new(config.history_limit),
            doc,
            catalog,
            cache,
            config,
            limits: limits(),
            annotations: None,
            state: EditorState::new(ViewTransform::default()),
            viewport: ScreenRect::from_min_size(
                ScreenPoint::new(0.0, 0.0),
                ScreenVec::new(1280.0, 800.0),
            ),
        }
    }

    fn settle(&mut self, outcome: EditorOutcome) -> EditorOutcome {
        if let Some(entry) = outcome.edit.clone() {
            self.history
                .commit(&mut self.doc, entry)
                .expect("the editor hands over edits that fit the document");
            self.cache.sync(&self.doc, &self.catalog);
        }
        outcome
    }

    pub fn command(&mut self, command: EditorCommand) -> EditorOutcome {
        let context = EditorContext {
            doc: &self.doc,
            catalog: &self.catalog,
            cache: &self.cache,
            config: &self.config,
            limits: &self.limits,
            annotations: self.annotations.as_ref(),
            viewport: self.viewport,
        };
        let outcome = self.state.handle_command(&context, command);
        self.settle(outcome)
    }

    pub fn pointer(&mut self, event: PointerEvent) -> EditorOutcome {
        let context = EditorContext {
            doc: &self.doc,
            catalog: &self.catalog,
            cache: &self.cache,
            config: &self.config,
            limits: &self.limits,
            annotations: self.annotations.as_ref(),
            viewport: self.viewport,
        };
        let outcome = self.state.handle_pointer(&context, event);
        self.settle(outcome)
    }

    pub fn focus_gained(&mut self) -> EditorOutcome {
        let context = EditorContext {
            doc: &self.doc,
            catalog: &self.catalog,
            cache: &self.cache,
            config: &self.config,
            limits: &self.limits,
            annotations: self.annotations.as_ref(),
            viewport: self.viewport,
        };
        self.state.on_focus_gained(&context)
    }

    pub fn undo(&mut self) {
        self.history.undo(&mut self.doc).expect("undo");
        self.cache.sync(&self.doc, &self.catalog);
    }

    pub fn screen(&self, point: CanvasPoint) -> ScreenPoint {
        self.state.view.to_screen(point)
    }

    pub fn press(&mut self, at: CanvasPoint, modifiers: Modifiers) -> EditorOutcome {
        let at = self.screen(at);
        self.pointer(PointerEvent::Press {
            at,
            button: PointerButton::Primary,
            modifiers,
        })
    }

    pub fn drag_to(&mut self, at: CanvasPoint, modifiers: Modifiers) -> EditorOutcome {
        let at = self.screen(at);
        self.pointer(PointerEvent::Move { at, modifiers })
    }

    pub fn release(&mut self, at: CanvasPoint, modifiers: Modifiers) -> EditorOutcome {
        let at = self.screen(at);
        self.pointer(PointerEvent::Release {
            at,
            button: PointerButton::Primary,
            modifiers,
        })
    }

    /// Press, one move and release, without modifiers.
    pub fn drag(&mut self, from: CanvasPoint, to: CanvasPoint) -> Vec<EditorOutcome> {
        let none = Modifiers::default();
        vec![
            self.press(from, none),
            self.drag_to(to, none),
            self.release(to, none),
        ]
    }

    pub fn node_center(&self, id: &str) -> CanvasPoint {
        self.cache
            .node(&easylabs_ir::NodeId::new(id))
            .expect("the node has a place")
            .rect
            .center()
    }

    pub fn input_at(&self, id: &str, input: &str) -> CanvasPoint {
        self.cache
            .node(&easylabs_ir::NodeId::new(id))
            .and_then(|shape| shape.input(input))
            .expect("the input is drawn")
    }

    pub fn output_at(&self, id: &str, output: &str) -> CanvasPoint {
        self.cache
            .node(&easylabs_ir::NodeId::new(id))
            .and_then(|shape| shape.output(output))
            .expect("the output is drawn")
    }
}

/// The keys of the messages, for compact assertions.
pub fn keys(messages: &[Msg]) -> Vec<&str> {
    messages
        .iter()
        .map(|message| message.key.as_ref())
        .collect()
}

pub fn ctrl() -> Modifiers {
    Modifiers {
        ctrl: true,
        ..Modifiers::default()
    }
}

pub fn shift() -> Modifiers {
    Modifiers {
        shift: true,
        ..Modifiers::default()
    }
}

/// The sample graph's shapes and problems: a shape at embedding_1.out, one problem at
/// linear_1 and its input x.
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

pub fn linear_x() -> PortAddr {
    PortAddr::Input {
        node: NodeId::new("linear_1"),
        input: "x".to_owned(),
    }
}

pub fn annotated(stamp: DocStamp) -> Annotations {
    let mut annotations = Annotations::new(stamp);
    annotations
        .port_types
        .insert(port("embedding_1", "out"), shape());
    let problem = ProblemRef {
        index: 0,
        code: "EL-API-232".to_owned(),
        what: Msg::new("test.what"),
    };
    annotations
        .node_problems
        .insert(NodeId::new("linear_1"), vec![problem.clone()]);
    annotations.port_problems.insert(linear_x(), vec![problem]);
    annotations
}

pub fn every_label() -> Vec<EditLabel> {
    vec![
        EditLabel::AddNode {
            block: BlockId::new("std.linear"),
        },
        EditLabel::RemoveNodes { count: 1 },
        EditLabel::Connect,
        EditLabel::Disconnect,
        EditLabel::MoveNodes { count: 2 },
        EditLabel::SetParam {
            name: "dim".to_owned(),
        },
        EditLabel::RenameNode,
        EditLabel::ReplaceBlock,
        EditLabel::AddOutput,
        EditLabel::RemoveOutput,
        EditLabel::Paste { count: 3 },
        EditLabel::Duplicate { count: 1 },
        EditLabel::MakeGroup,
        EditLabel::Ungroup,
        EditLabel::CollapseGroup { collapsed: true },
        EditLabel::CollapseGroup { collapsed: false },
        EditLabel::RenameGroup,
        EditLabel::MoveGroup,
        EditLabel::SwitchFlow,
    ]
}
