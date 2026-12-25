//! The key table: how [`EditorState`] answers an [`EditorCommand`].

use crate::state::{candidate_texts, connected, refused};
use crate::text::{count, text};
use crate::{
    CanvasPoint, CanvasRequest, CanvasVec, ConnectSession, Direction, EditLabel, EditorCommand,
    EditorContext, EditorOutcome, EditorState, Entry, Focus, LayoutSpacing, Msg, PortAddr,
    ScreenPoint, ScreenVec, ViewTransform, WireEnd, WireId, along_a_wire, nearest_in_direction,
    ports_of_node,
};
use easylabs_ir::PortRef;

pub(crate) fn step(edit: crate::Edit, label: EditLabel) -> Entry {
    Entry {
        edit,
        label,
        merge: None,
    }
}

/// The view zoomed to exactly `zoom` (within `range`) about `anchor`.
pub(crate) fn zoom_to(
    view: ViewTransform,
    anchor: ScreenPoint,
    zoom: f32,
    range: crate::ZoomRange,
) -> ViewTransform {
    let under = view.to_canvas(anchor);
    let zoom = range.clamp(zoom);
    ViewTransform {
        pan: ScreenVec::new(anchor.x - under.x * zoom, anchor.y - under.y * zoom),
        zoom,
    }
}

impl EditorState {
    /// Answers one command from the keyboard. See [`EditorCommand`] for what each does.
    pub fn handle_command(
        &mut self,
        context: &EditorContext<'_>,
        command: EditorCommand,
    ) -> EditorOutcome {
        self.reconcile(context);
        match command {
            EditorCommand::Move(direction) => self.move_focus(context, direction),
            EditorCommand::Activate => self.activate(context),
            EditorCommand::Back => self.back(context),
            EditorCommand::ToggleSelection => self.toggle_selection(),
            EditorCommand::SelectAll => {
                self.selection
                    .set(context.doc.graph().nodes.iter().map(|node| node.id.clone()));
                EditorOutcome::say(vec![
                    Msg::new("graph.selection.all").with("count", count(self.selection.len())),
                ])
            }
            EditorCommand::Delete => self.delete(context),
            EditorCommand::Nudge { direction, large } => self.nudge(context, direction, large),
            EditorCommand::PanView(direction) => {
                let (x, y) = direction.unit();
                let distance = context.config.key_pan_step;
                self.view = self
                    .view
                    .panned(ScreenVec::new(-x * distance, -y * distance));
                EditorOutcome::default()
            }
            EditorCommand::Duplicate => self.duplicate(context),
            EditorCommand::Copy => self.copy(context),
            EditorCommand::Cut => self.cut(context),
            EditorCommand::Paste(clipboard) => self.paste(context, &clipboard),
            EditorCommand::Rename => self.ask_for_node(CanvasRequest::Rename),
            EditorCommand::Inspect => self.ask_for_node(CanvasRequest::OpenInspector),
            EditorCommand::AddNode => {
                EditorOutcome::ask(CanvasRequest::AddNodeAt(self.add_point(context)))
            }
            EditorCommand::NextProblem => self.walk_problems(context, true),
            EditorCommand::PreviousProblem => self.walk_problems(context, false),
            EditorCommand::ZoomIn => self.zoom_by(context, context.config.key_zoom_factor),
            EditorCommand::ZoomOut => self.zoom_by(context, 1.0 / context.config.key_zoom_factor),
            EditorCommand::ZoomReset => {
                self.view = zoom_to(
                    self.view,
                    context.viewport.center(),
                    1.0,
                    context.config.zoom,
                );
                self.zoom_said()
            }
            EditorCommand::FitView => {
                let cache = context.cache;
                if let Some((content, start)) = cache.content_bounds().zip(cache.beginning()) {
                    self.view = ViewTransform::fit(
                        content,
                        start,
                        context.viewport,
                        context.config.fit_margin,
                        context.config.zoom,
                    );
                }
                self.zoom_said()
            }
        }
    }

    fn zoom_by(&mut self, context: &EditorContext<'_>, factor: f32) -> EditorOutcome {
        self.view = zoom_to(
            self.view,
            context.viewport.center(),
            self.view.zoom * factor,
            context.config.zoom,
        );
        self.zoom_said()
    }

    fn zoom_said(&self) -> EditorOutcome {
        let percent = (self.view.zoom * 100.0).round();
        let percent = if percent.is_finite() {
            percent as i64
        } else {
            0
        };
        EditorOutcome::say(vec![
            Msg::new("graph.view.zoom").with("percent", crate::Arg::Int(percent)),
        ])
    }

    fn ask_for_node(&self, request: fn(easylabs_ir::NodeId) -> CanvasRequest) -> EditorOutcome {
        self.focus
            .node()
            .map_or_else(EditorOutcome::default, |node| {
                EditorOutcome::ask(request(node.clone()))
            })
    }

    /// Where a node added by keyboard goes: right of the focused node, or the middle of the
    /// view.
    fn add_point(&self, context: &EditorContext<'_>) -> CanvasPoint {
        match self.focus.node().and_then(|node| context.cache.node(node)) {
            Some(shape) => CanvasPoint::new(
                shape.rect.max.x + LayoutSpacing::default().column_gap,
                shape.rect.min.y,
            ),
            None => self.view.to_canvas(context.viewport.center()),
        }
    }

    fn move_focus(&mut self, context: &EditorContext<'_>, direction: Direction) -> EditorOutcome {
        if let Some(session) = self.connect.as_mut() {
            session.step(direction.is_forward());
            return EditorOutcome::say(candidate_texts(session, context.doc, context.annotations));
        }
        let doc = context.doc;
        let next = match &self.focus {
            Focus::None => match self.node_near_middle(context) {
                Some(node) => Focus::Node(node),
                None => return EditorOutcome::say(vec![Msg::new("graph.focus.empty")]),
            },
            Focus::Node(node) => {
                let Some(from) = context.cache.node(node).map(|shape| shape.rect.center()) else {
                    return EditorOutcome::default();
                };
                let nearest = nearest_in_direction(doc, context.cache, from, direction, Some(node));
                match nearest.or_else(|| along_a_wire(doc, context.cache, node, direction)) {
                    Some(found) => Focus::Node(found),
                    None => {
                        let key = format!("graph.focus.no_node.{}", direction.name());
                        return EditorOutcome::say(vec![Msg::new(key)]);
                    }
                }
            }
            Focus::Port(port) => {
                let ports = ports_of_node(doc, context.catalog, port.node());
                let Some(index) = ports.iter().position(|found| found == port) else {
                    return EditorOutcome::default();
                };
                let next = if direction.is_forward() {
                    index + 1
                } else {
                    index + ports.len() - 1
                };
                Focus::Port(ports[next % ports.len()].clone())
            }
            Focus::Wire(WireId(end)) => match (direction.is_forward(), end) {
                (false, _) => match doc.source_of(end) {
                    Some(source) => Focus::Node(source.node.clone()),
                    None => return EditorOutcome::default(),
                },
                (true, WireEnd::Input { node, .. }) => Focus::Node(node.clone()),
                (true, WireEnd::GraphOutput { position }) => Focus::OutputSlot(*position),
            },
            Focus::OutputSlot(position) => match direction {
                Direction::Up if *position > 0 => Focus::OutputSlot(position - 1),
                Direction::Down if *position < doc.graph().outputs.len() => {
                    Focus::OutputSlot(position + 1)
                }
                Direction::Left => {
                    let Some(from) = context.cache.slot_position(*position) else {
                        return EditorOutcome::default();
                    };
                    match nearest_in_direction(doc, context.cache, from, direction, None) {
                        Some(found) => Focus::Node(found),
                        None => {
                            return EditorOutcome::say(vec![Msg::new("graph.focus.no_node.left")]);
                        }
                    }
                }
                _ => return EditorOutcome::default(),
            },
        };
        self.focus_on(context, next)
    }

    fn activate(&mut self, context: &EditorContext<'_>) -> EditorOutcome {
        if let Some(session) = self.connect.take() {
            let Some(candidate) = session.current() else {
                return EditorOutcome::default();
            };
            return self.connect_to(context, &session.from, &candidate.to, None);
        }
        match self.focus.clone() {
            Focus::Node(node) => match ports_of_node(context.doc, context.catalog, &node)
                .into_iter()
                .next()
            {
                Some(port) => self.focus_on(context, Focus::Port(port)),
                None => EditorOutcome::default(),
            },
            Focus::Port(PortAddr::Output { node, port }) => {
                let from = PortRef { node, port };
                let source = text(format!("{}.{}", from.node, from.port));
                let session =
                    ConnectSession::start(context.doc, context.catalog, context.cache, from);
                if session.candidates.is_empty() {
                    return EditorOutcome::say(vec![
                        Msg::new("graph.connect.no_candidates").with("source", source),
                    ]);
                }
                let mut announce = vec![Msg::new("graph.connect.start").with("source", source)];
                announce.extend(candidate_texts(&session, context.doc, context.annotations));
                self.connect = Some(session);
                EditorOutcome::say(announce)
            }
            _ => EditorOutcome::default(),
        }
    }

    /// Plans the wire from `from` to `to`, moving it away from `detached` if given.
    pub(crate) fn connect_to(
        &mut self,
        context: &EditorContext<'_>,
        from: &PortRef,
        to: &WireEnd,
        detached: Option<&WireEnd>,
    ) -> EditorOutcome {
        let doc = context.doc;
        if let Err(refusal) = crate::can_connect(doc, context.catalog, from, to) {
            return EditorOutcome::say(vec![refusal.message()]);
        }
        let appends = matches!(to, WireEnd::GraphOutput { position } if *position == doc.graph().outputs.len());
        let planned = if appends {
            doc.plan_add_output(from.clone(), context.limits)
        } else {
            doc.plan_connect(from.clone(), to.clone())
        };
        let mut edit = match planned {
            Ok(edit) => edit,
            Err(error) => return EditorOutcome::say(vec![refused(&error)]),
        };
        if let Some(detached) = detached {
            // The wire is connected first and then taken from its old end: removing a model
            // output first would move the positions of the later ones.
            match doc.plan_disconnect(detached) {
                Ok(cut) => edit = crate::Edit::Group(vec![edit, cut]),
                Err(error) => return EditorOutcome::say(vec![refused(&error)]),
            }
        }
        let label = if appends && detached.is_none() {
            EditLabel::AddOutput
        } else {
            EditLabel::Connect
        };
        EditorOutcome::change(step(edit, label), vec![connected(from, to)])
    }

    fn back(&mut self, context: &EditorContext<'_>) -> EditorOutcome {
        if self.gesture != crate::Gesture::Idle {
            return self.cancel_gesture(context);
        }
        if self.connect.take().is_some() {
            return EditorOutcome::say(vec![Msg::new("graph.connect.cancelled")]);
        }
        if let Focus::Port(port) = &self.focus {
            let node = port.node().clone();
            return self.focus_on(context, Focus::Node(node));
        }
        if !self.selection.is_empty() {
            self.selection.clear();
            return EditorOutcome::say(vec![Msg::new("graph.selection.cleared")]);
        }
        EditorOutcome::default()
    }

    fn toggle_selection(&mut self) -> EditorOutcome {
        let Focus::Node(node) = &self.focus else {
            return EditorOutcome::default();
        };
        let key = if self.selection.toggle(node) {
            "graph.selection.added"
        } else {
            "graph.selection.removed"
        };
        EditorOutcome::say(vec![Msg::new(key).with("node", text(node))])
    }

    pub(crate) fn delete(&mut self, context: &EditorContext<'_>) -> EditorOutcome {
        let doc = context.doc;
        let wire_end = match &self.focus {
            Focus::Wire(WireId(end)) => Some(end.clone()),
            Focus::Port(PortAddr::Input { node, input }) => {
                let end = WireEnd::Input {
                    node: node.clone(),
                    input: input.clone(),
                };
                doc.source_of(&end).is_some().then_some(end)
            }
            _ => None,
        };
        if let Some(end) = wire_end {
            return match doc.plan_disconnect(&end) {
                Ok(edit) => EditorOutcome::change(
                    step(edit, EditLabel::Disconnect),
                    vec![Msg::new("graph.wire.removed")],
                ),
                Err(error) => EditorOutcome::say(vec![refused(&error)]),
            };
        }
        if let Focus::OutputSlot(position) = self.focus
            && position < doc.graph().outputs.len()
        {
            return match doc.plan_remove_output(position) {
                Ok(edit) => EditorOutcome::change(
                    step(edit, EditLabel::RemoveOutput),
                    vec![Msg::new("graph.output.removed")],
                ),
                Err(error) => EditorOutcome::say(vec![refused(&error)]),
            };
        }
        let targets = self.targets();
        self.remove_nodes(context, &targets)
    }

    /// Removes `targets` with their wires, and clears the selection; nothing if `targets` is
    /// empty.
    pub(crate) fn remove_nodes(
        &mut self,
        context: &EditorContext<'_>,
        targets: &std::collections::BTreeSet<easylabs_ir::NodeId>,
    ) -> EditorOutcome {
        if targets.is_empty() {
            return EditorOutcome::default();
        }
        match context.doc.plan_remove(targets) {
            Ok(edit) => {
                self.selection.clear();
                if self.focus.node().is_some_and(|node| targets.contains(node)) {
                    self.focus = Focus::None;
                }
                let label = EditLabel::RemoveNodes {
                    count: targets.len(),
                };
                let said = Msg::new("graph.nodes.deleted").with("count", count(targets.len()));
                EditorOutcome::change(step(edit, label), vec![said])
            }
            Err(error) => EditorOutcome::say(vec![refused(&error)]),
        }
    }

    fn nudge(
        &mut self,
        context: &EditorContext<'_>,
        direction: Direction,
        large: bool,
    ) -> EditorOutcome {
        let (x, y) = direction.unit();
        let distance = context.config.grid_step * if large { 4.0 } else { 1.0 };
        let offset = CanvasVec::new(x * distance, y * distance);
        let moves: Vec<_> = self
            .targets()
            .into_iter()
            .filter_map(|node| {
                let at = context.doc.position(&node)?;
                Some((node, at + offset))
            })
            .collect();
        if moves.is_empty() {
            return EditorOutcome::default();
        }
        match context.doc.plan_move(&moves) {
            Ok(edit) => EditorOutcome::change(
                step(edit, EditLabel::MoveNodes { count: moves.len() }),
                Vec::new(),
            ),
            Err(error) => EditorOutcome::say(vec![refused(&error)]),
        }
    }
}
