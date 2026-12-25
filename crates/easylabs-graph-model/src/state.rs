//! The state of the editor between two inputs, and what it hands back.
//!
//! [`EditorState`] holds what belongs to the editing session (selection, focus, the
//! gesture in progress, the view, connecting by keyboard) and nothing of the document. It
//! reads the document through an [`EditorContext`] and answers every input with an
//! [`EditorOutcome`]: an edit for the caller to commit to the history, texts to announce,
//! and requests to the drawing layer. It never applies an edit itself.

use crate::text::{int, text};
use crate::{
    Annotations, CanvasPoint, CanvasRect, ConnectSession, DocStamp, EditError, EditorConfig, Focus,
    GeometryCache, GraphDoc, HitTarget, Msg, PortCatalog, ProblemRef, RecordedEdit, ScreenRect,
    ScreenVec, Selection, ViewTransform, WireEnd, describe_node, describe_port, describe_slot,
    describe_wire,
};
use easylabs_ir::{GraphLimits, NodeId, PortRef};

/// What the editor reads to answer an input. Everything is borrowed; the caller keeps the
/// document, its history and the geometry, and syncs the geometry after each edit.
#[derive(Debug, Clone, Copy)]
pub struct EditorContext<'a> {
    /// The document.
    pub doc: &'a GraphDoc,
    /// The ports of the blocks.
    pub catalog: &'a PortCatalog,
    /// The geometry, synced to `doc`.
    pub cache: &'a GeometryCache,
    /// The settings.
    pub config: &'a EditorConfig,
    /// The limits of the safety profile.
    pub limits: &'a GraphLimits,
    /// The last answer of the core, if any.
    pub annotations: Option<&'a Annotations>,
    /// The part of the window the canvas fills.
    pub viewport: ScreenRect,
}

/// A gesture of the pointer in progress.
#[derive(Debug, Clone, PartialEq, Default)]
pub enum Gesture {
    /// None.
    #[default]
    Idle,
    /// Moving the view; `last` is where the pointer was.
    Pan {
        /// The pointer at the last event.
        last: crate::ScreenPoint,
    },
    /// Moving nodes. Every step is an edit with the merge key `Drag(gesture)`, so the whole
    /// drag is one step of the history.
    NodeDrag {
        /// The number of the drag.
        gesture: u64,
        /// The dragged nodes and where they were when the drag began.
        origins: Vec<(NodeId, CanvasPoint)>,
        /// Where the pointer took hold.
        grab: CanvasPoint,
    },
    /// A selection frame.
    BoxSelect {
        /// Where it began.
        start: CanvasPoint,
        /// Where the pointer is.
        current: CanvasPoint,
        /// The selection before, kept with Shift or Ctrl and restored by Esc.
        base: Selection,
    },
    /// A wire being drawn from an output.
    WireDrag {
        /// The output.
        from: PortRef,
        /// Where the pointer took hold.
        grab: CanvasPoint,
        /// Where the pointer is.
        current: CanvasPoint,
        /// The end the wire was taken from, when an existing wire is being moved.
        detached: Option<WireEnd>,
    },
}

/// What the drawing layer should do beyond drawing.
#[derive(Debug, Clone, PartialEq)]
pub enum CanvasRequest {
    /// Open the inspector of a node.
    OpenInspector(NodeId),
    /// Open the block search to add a node at this point.
    AddNodeAt(CanvasPoint),
    /// Let the person rename a node.
    Rename(NodeId),
    /// Show this problem in the problem panel.
    ShowProblem(ProblemRef),
    /// Put this text on the clipboard.
    CopyText(String),
    /// Open the context menu for what lies at the point.
    ContextMenu {
        /// Where.
        at: CanvasPoint,
        /// What lies there.
        target: HitTarget,
    },
}

/// The answer to one input.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct EditorOutcome {
    /// An edit for the caller to commit to the history.
    pub edit: Option<RecordedEdit>,
    /// Texts for the screen reader, in this order (a polite live region).
    pub announce: Vec<Msg>,
    /// A request to the drawing layer.
    pub request: Option<CanvasRequest>,
}

impl EditorOutcome {
    pub(crate) fn say(announce: Vec<Msg>) -> Self {
        Self {
            announce,
            ..Self::default()
        }
    }

    pub(crate) fn ask(request: CanvasRequest) -> Self {
        Self {
            request: Some(request),
            ..Self::default()
        }
    }

    pub(crate) fn change(edit: RecordedEdit, announce: Vec<Msg>) -> Self {
        Self {
            edit: Some(edit),
            announce,
            request: None,
        }
    }
}

/// The editing session of one graph: selection, focus, gesture, view and connecting by
/// keyboard. See the module documentation.
#[derive(Debug, Clone, PartialEq)]
pub struct EditorState {
    /// The selected nodes.
    pub selection: Selection,
    /// The keyboard focus.
    pub focus: Focus,
    /// The pointer gesture in progress.
    pub gesture: Gesture,
    /// The view on the canvas.
    pub view: ViewTransform,
    /// Connecting by keyboard, while it lasts.
    pub connect: Option<ConnectSession>,
    pub(crate) next_gesture: u64,
    /// The check whose problems F8 walks through, and where in its list the walk is.
    pub(crate) problem_cursor: Option<(DocStamp, usize)>,
}

impl EditorState {
    /// A session with nothing selected or focused, showing `view`.
    pub fn new(view: ViewTransform) -> Self {
        Self {
            selection: Selection::new(),
            focus: Focus::None,
            gesture: Gesture::Idle,
            view,
            connect: None,
            next_gesture: 0,
            problem_cursor: None,
        }
    }

    /// Forgets what the document no longer has, for example after an undo: selected nodes,
    /// the focus (a port that is gone falls back to its node) and connecting from an output
    /// that is gone. Every input calls this first.
    pub fn reconcile(&mut self, context: &EditorContext<'_>) {
        let doc = context.doc;
        self.selection.retain_existing(doc);
        if !self.focus.exists_in(doc, context.catalog) {
            self.focus = match self.focus.node() {
                Some(node) if doc.contains(node) => Focus::Node(node.clone()),
                _ => Focus::None,
            };
        }
        if self
            .connect
            .as_ref()
            .is_some_and(|session| !doc.contains(&session.from.node))
        {
            self.connect = None;
        }
    }

    /// Called when the canvas gains the keyboard focus: describes the canvas and focuses
    /// the node nearest to the middle of the view if nothing has the focus.
    pub fn on_focus_gained(&mut self, context: &EditorContext<'_>) -> EditorOutcome {
        self.reconcile(context);
        let canvas = crate::describe_canvas(context.doc, context.annotations);
        let mut announce = vec![canvas.name];
        announce.extend(canvas.details);
        if self.focus == Focus::None
            && let Some(node) = self.node_near_middle(context)
        {
            self.focus = Focus::Node(node);
            announce.extend(self.describe_focus(context));
        }
        EditorOutcome::say(announce)
    }

    /// A number for a new drag, different from every earlier one of this session.
    pub(crate) fn new_gesture(&mut self) -> u64 {
        self.next_gesture += 1;
        self.next_gesture
    }

    /// The node whose centre is nearest to the middle of the view.
    pub(crate) fn node_near_middle(&self, context: &EditorContext<'_>) -> Option<NodeId> {
        let middle = self.view.to_canvas(context.viewport.center());
        context
            .doc
            .graph()
            .nodes
            .iter()
            .filter_map(|node| {
                let shape = context.cache.node(&node.id)?;
                Some((shape.rect.center().distance(middle), &node.id))
            })
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|(_, node)| node.clone())
    }

    /// What the screen reader says when the focus lands somewhere: the name, and for ports,
    /// wires and slots also the details.
    pub(crate) fn describe_focus(&self, context: &EditorContext<'_>) -> Vec<Msg> {
        let (doc, catalog, annotations) = (context.doc, context.catalog, context.annotations);
        let described = match &self.focus {
            Focus::None => return Vec::new(),
            Focus::Node(node) => {
                let selected = self.selection.contains(node);
                return describe_node(doc, catalog, annotations, node, selected)
                    .map(|found| vec![found.name])
                    .unwrap_or_default();
            }
            Focus::Port(port) => describe_port(doc, catalog, annotations, port),
            Focus::Wire(wire) => describe_wire(doc, annotations, wire),
            Focus::OutputSlot(position) => describe_slot(doc, annotations, *position),
        };
        described
            .map(|found| std::iter::once(found.name).chain(found.details).collect())
            .unwrap_or_default()
    }

    /// The rectangle of what has the focus, on the canvas.
    pub(crate) fn focus_rect(&self, context: &EditorContext<'_>) -> Option<CanvasRect> {
        let cache = context.cache;
        let around = |point: CanvasPoint| {
            CanvasRect::from_corners(point, point).expand(cache.metrics().port_hit_radius)
        };
        match &self.focus {
            Focus::None => None,
            Focus::Node(node) => cache.node(node).map(|shape| shape.rect),
            Focus::Port(port) => cache.port_position(port).map(around),
            Focus::Wire(wire) => cache.wire(wire).map(|geometry| geometry.bounds),
            Focus::OutputSlot(position) => cache.slot_position(*position).map(around),
        }
    }

    /// Moves the view just enough that the focus is visible, `fit_margin` from the edges.
    pub(crate) fn reveal_focus(&mut self, context: &EditorContext<'_>) {
        let Some(rect) = self.focus_rect(context) else {
            return;
        };
        let shown = self.view.rect_to_screen(rect);
        let margin = context.config.fit_margin;
        let room = context.viewport;
        let shift = |low: f32, high: f32, min: f32, max: f32| {
            if high - low > max - min - 2.0 * margin || low < min + margin {
                min + margin - low
            } else if high > max - margin {
                max - margin - high
            } else {
                0.0
            }
        };
        let dx = shift(shown.min.x, shown.max.x, room.min.x, room.max.x);
        let dy = shift(shown.min.y, shown.max.y, room.min.y, room.max.y);
        self.view = self.view.panned(ScreenVec::new(dx, dy));
    }

    /// Moves the focus, shows it and says where it is.
    pub(crate) fn focus_on(&mut self, context: &EditorContext<'_>, focus: Focus) -> EditorOutcome {
        self.focus = focus;
        self.reveal_focus(context);
        EditorOutcome::say(self.describe_focus(context))
    }

    /// The nodes an action on "the selection" works on: the selection, or else the node in
    /// focus.
    pub(crate) fn targets(&self) -> std::collections::BTreeSet<NodeId> {
        if !self.selection.is_empty() {
            return self.selection.nodes().clone();
        }
        self.focus.node().cloned().into_iter().collect()
    }
}

/// A refused edit as a text.
pub(crate) fn refused(error: &EditError) -> Msg {
    match error {
        EditError::TooManyNodes { maximum } => {
            Msg::new("graph.edit.too_many_nodes").with("maximum", int(*maximum))
        }
        EditError::TooManyOutputs { maximum } => {
            Msg::new("graph.edit.too_many_outputs").with("maximum", int(*maximum))
        }
        other => {
            Msg::new("graph.edit.refused").with("code", crate::Arg::Code(other.code().to_owned()))
        }
    }
}

/// "Connected: a.out → b.x" or "Connected: a.out → model output 2".
pub(crate) fn connected(from: &PortRef, to: &WireEnd) -> Msg {
    let from = text(format!("{}.{}", from.node, from.port));
    match to {
        WireEnd::Input { node, input } => Msg::new("graph.connect.done")
            .with("from", from)
            .with("to", text(format!("{node}.{input}"))),
        WireEnd::GraphOutput { position } => Msg::new("graph.connect.done_output")
            .with("from", from)
            .with("position", int(position + 1)),
    }
}

/// What connecting by keyboard says about its chosen candidate.
pub(crate) fn candidate_texts(
    session: &ConnectSession,
    doc: &GraphDoc,
    annotations: Option<&Annotations>,
) -> Vec<Msg> {
    let Some(candidate) = session.current() else {
        return Vec::new();
    };
    let target = match &candidate.to {
        WireEnd::Input { node, input } => Msg::new("graph.connect.candidate.input")
            .with("input", text(input))
            .with("node", text(node)),
        WireEnd::GraphOutput { position } if *position < doc.graph().outputs.len() => {
            Msg::new("graph.connect.candidate.slot").with("position", int(position + 1))
        }
        WireEnd::GraphOutput { .. } => Msg::new("graph.connect.candidate.free_slot"),
    };
    let mut texts = vec![
        target,
        Msg::new("graph.connect.position")
            .with("index", int(session.index + 1))
            .with("total", int(session.candidates.len())),
    ];
    if let Some(shape) = annotations.and_then(|annotations| annotations.shape_of(&session.from)) {
        texts.push(Msg::new("graph.connect.shape").with("shape", text(shape)));
    }
    if let Some(replaces) = &candidate.replaces {
        texts.push(Msg::new("graph.connect.replaces").with(
            "source",
            text(format!("{}.{}", replaces.node, replaces.port)),
        ));
    }
    texts
}
