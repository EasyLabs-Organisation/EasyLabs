//! The pointer: how [`EditorState`] answers a [`PointerEvent`].

use crate::state::refused;
use crate::{
    CanvasPoint, CanvasRect, CanvasRequest, ConnectPreview, ConnectRefusal, EditLabel,
    EditorConfig, EditorContext, EditorOutcome, EditorState, Entry, Focus, Gesture, HitTarget,
    MergeKey, Modifiers, Msg, PointerButton, PointerEvent, PortAddr, ScreenPoint, ScreenVec,
    ViewTransform, WireEnd, can_connect,
};
use easylabs_ir::PortRef;

impl EditorState {
    /// Answers one event of the pointer.
    ///
    /// Primary button: on an output a wire is drawn; on a wired input or model output slot
    /// the wire is taken away (dropped on nothing it is removed); on a node it is selected
    /// (Ctrl toggles) and dragged; on empty canvas a selection frame is drawn (Shift or
    /// Ctrl add to the selection). The middle button, or the primary one with Space held,
    /// moves the view. The wheel moves the view (sideways with Shift) and zooms about the
    /// pointer with Ctrl. A double click on empty canvas asks for the block search, the
    /// secondary button for a context menu.
    ///
    /// A press that moves less than [`EditorConfig::drag_distance`] is a click: a hand trembles,
    /// and nothing the person put down moves with it.
    pub fn handle_pointer(
        &mut self,
        context: &EditorContext<'_>,
        event: PointerEvent,
    ) -> EditorOutcome {
        self.reconcile(context);
        match event {
            PointerEvent::Press {
                at,
                button,
                modifiers,
            } => self.press(context, at, button, modifiers),
            PointerEvent::Move { at, .. } => self.pointer_moved(context, at),
            PointerEvent::Release { at, .. } => self.release(context, at),
            PointerEvent::Scroll {
                at,
                delta,
                modifiers,
            } => {
                let config = context.config;
                self.view = if modifiers.ctrl {
                    let factor = (delta.y * config.wheel_zoom_speed).exp();
                    self.view.zoom_about(at, factor, config.zoom)
                } else if modifiers.shift {
                    self.view.panned(ScreenVec::new(delta.y, delta.x))
                } else {
                    self.view.panned(delta)
                };
                EditorOutcome::default()
            }
            PointerEvent::Zoom { at, factor } => {
                self.view = self.view.zoom_about(at, factor, context.config.zoom);
                EditorOutcome::default()
            }
            PointerEvent::DoubleClick { at, button } => {
                if button == PointerButton::Primary && self.hit(context, at) == HitTarget::Empty {
                    return EditorOutcome::ask(CanvasRequest::AddNodeAt(self.view.to_canvas(at)));
                }
                EditorOutcome::default()
            }
        }
    }

    /// What lies under a point of the window. Wires answer within the wire tolerance on
    /// the screen.
    fn hit(&self, context: &EditorContext<'_>, at: ScreenPoint) -> HitTarget {
        self.hit_canvas(context, self.view.to_canvas(at))
    }

    fn hit_canvas(&self, context: &EditorContext<'_>, at: CanvasPoint) -> HitTarget {
        let tolerance = self
            .view
            .length_to_canvas(context.config.wire_hit_tolerance);
        context.cache.hit_test(at, tolerance)
    }

    fn press(
        &mut self,
        context: &EditorContext<'_>,
        at: ScreenPoint,
        button: PointerButton,
        modifiers: Modifiers,
    ) -> EditorOutcome {
        if button == PointerButton::Middle || (button == PointerButton::Primary && modifiers.space)
        {
            self.gesture = Gesture::Pan { last: at };
            return EditorOutcome::default();
        }
        let point = self.view.to_canvas(at);
        let target = self.hit_canvas(context, point);
        if button == PointerButton::Secondary {
            if let HitTarget::NodeHeader(node) | HitTarget::NodeBody(node) = &target {
                if !self.selection.contains(node) {
                    self.selection.set([node.clone()]);
                }
                self.focus = Focus::Node(node.clone());
            }
            return EditorOutcome::ask(CanvasRequest::ContextMenu { at: point, target });
        }
        if button != PointerButton::Primary {
            return EditorOutcome::default();
        }
        self.connect = None;
        let doc = context.doc;
        let additive = modifiers.shift || modifiers.ctrl;
        match target {
            HitTarget::OutputPort(PortAddr::Output { node, port }) => {
                self.focus = Focus::Port(PortAddr::Output {
                    node: node.clone(),
                    port: port.clone(),
                });
                let from = PortRef { node, port };
                self.gesture = Gesture::WireDrag {
                    from,
                    grab: point,
                    current: point,
                    detached: None,
                };
            }
            HitTarget::InputPort(PortAddr::Input { node, input }) => {
                let end = WireEnd::Input {
                    node: node.clone(),
                    input: input.clone(),
                };
                if let Some(from) = doc.source_of(&end).cloned() {
                    self.gesture = Gesture::WireDrag {
                        from,
                        grab: point,
                        current: point,
                        detached: Some(end),
                    };
                }
                self.focus = Focus::Port(PortAddr::Input { node, input });
            }
            HitTarget::OutputSlot(position) => {
                let end = WireEnd::GraphOutput { position };
                if let Some(from) = doc.source_of(&end).cloned() {
                    self.gesture = Gesture::WireDrag {
                        from,
                        grab: point,
                        current: point,
                        detached: Some(end),
                    };
                }
                self.focus = Focus::OutputSlot(position);
            }
            HitTarget::NodeHeader(node) | HitTarget::NodeBody(node) => {
                self.focus = Focus::Node(node.clone());
                if modifiers.ctrl {
                    self.selection.toggle(&node);
                    return EditorOutcome::default();
                }
                if !self.selection.contains(&node) {
                    if modifiers.shift {
                        self.selection.insert(node.clone());
                    } else {
                        self.selection.set([node.clone()]);
                    }
                }
                let origins = self
                    .selection
                    .iter()
                    .filter_map(|id| Some((id.clone(), doc.position(id)?)))
                    .collect();
                let gesture = self.new_gesture();
                self.gesture = Gesture::NodeDrag {
                    gesture,
                    origins,
                    grab: point,
                };
            }
            HitTarget::Wire(wire) => {
                self.focus = Focus::Wire(wire);
                if !additive {
                    self.selection.clear();
                }
            }
            HitTarget::OutputNode
            | HitTarget::Empty
            | HitTarget::InputPort(_)
            | HitTarget::OutputPort(_) => {
                if !additive {
                    self.selection.clear();
                }
                if target == HitTarget::Empty {
                    if !additive {
                        // Nothing is chosen now, for the keys neither: Delete would take away
                        // something nobody sees marked.
                        self.focus = Focus::None;
                    }
                    let base = self.selection.clone();
                    self.gesture = Gesture::BoxSelect {
                        start: point,
                        current: point,
                        base,
                    };
                }
            }
        }
        EditorOutcome::default()
    }

    fn pointer_moved(&mut self, context: &EditorContext<'_>, at: ScreenPoint) -> EditorOutcome {
        let point = self.view.to_canvas(at);
        match &mut self.gesture {
            Gesture::Idle => EditorOutcome::default(),
            Gesture::Pan { last } => {
                let offset = at - *last;
                *last = at;
                self.view = self.view.panned(offset);
                EditorOutcome::default()
            }
            Gesture::NodeDrag {
                gesture,
                origins,
                grab,
            } => {
                let offset = point - *grab;
                let doc = context.doc;
                let mut nodes = origins.iter();
                let is_in_place = nodes.all(|(node, from)| doc.position(node) == Some(*from));
                if is_in_place && is_click(&self.view, context.config, *grab, point) {
                    return EditorOutcome::default();
                }
                let targets: Vec<_> = origins
                    .iter()
                    .map(|(node, from)| (node.clone(), *from + offset))
                    .collect();
                let gesture = *gesture;
                drag_step(context, &targets, gesture)
            }
            Gesture::BoxSelect {
                start,
                current,
                base,
            } => {
                *current = point;
                let frame = CanvasRect::from_corners(*start, point);
                let mut selection = base.clone();
                for node in context.cache.nodes_in_rect(frame) {
                    selection.insert(node);
                }
                self.selection = selection;
                EditorOutcome::default()
            }
            Gesture::WireDrag { current, .. } => {
                *current = point;
                EditorOutcome::default()
            }
        }
    }

    fn release(&mut self, context: &EditorContext<'_>, at: ScreenPoint) -> EditorOutcome {
        let moved = self.pointer_moved(context, at);
        match std::mem::take(&mut self.gesture) {
            Gesture::WireDrag {
                from,
                grab,
                current,
                detached,
            } => {
                if is_click(&self.view, context.config, grab, current) {
                    return EditorOutcome::default();
                }
                let Some(end) = self.drop_end(context, current) else {
                    let Some(detached) = detached else {
                        return EditorOutcome::default();
                    };
                    return match context.doc.plan_disconnect(&detached) {
                        Ok(edit) => {
                            let label = EditLabel::Disconnect;
                            let entry = Entry {
                                edit,
                                label,
                                merge: None,
                            };
                            EditorOutcome::change(entry, vec![Msg::new("graph.wire.removed")])
                        }
                        Err(error) => EditorOutcome::say(vec![refused(&error)]),
                    };
                };
                if Some(&end) == detached.as_ref() {
                    return EditorOutcome::default();
                }
                self.connect_to(context, &from, &end, detached.as_ref())
            }
            _ => moved,
        }
    }

    /// The end under a canvas point a dragged wire may be dropped on.
    fn drop_end(&self, context: &EditorContext<'_>, at: CanvasPoint) -> Option<WireEnd> {
        match self.hit_canvas(context, at) {
            HitTarget::InputPort(PortAddr::Input { node, input }) => {
                Some(WireEnd::Input { node, input })
            }
            HitTarget::OutputSlot(position) => Some(WireEnd::GraphOutput { position }),
            _ => None,
        }
    }

    /// While a wire is dragged: the end under the pointer and whether the wire may end
    /// there, so that the drawing layer can mark it.
    pub fn drop_target(
        &self,
        context: &EditorContext<'_>,
    ) -> Option<(WireEnd, Result<ConnectPreview, ConnectRefusal>)> {
        let Gesture::WireDrag { from, current, .. } = &self.gesture else {
            return None;
        };
        let end = self.drop_end(context, *current)?;
        let verdict = can_connect(context.doc, context.catalog, from, &end);
        Some((end, verdict))
    }

    /// Ends the gesture in progress without its effect: dragged nodes go back (the step
    /// merges with the drag into nothing), a frame restores the selection before it.
    pub(crate) fn cancel_gesture(&mut self, context: &EditorContext<'_>) -> EditorOutcome {
        match std::mem::take(&mut self.gesture) {
            Gesture::NodeDrag {
                gesture, origins, ..
            } => drag_step(context, &origins, gesture),
            Gesture::BoxSelect { base, .. } => {
                self.selection = base;
                EditorOutcome::default()
            }
            Gesture::WireDrag { .. } => {
                EditorOutcome::say(vec![Msg::new("graph.connect.cancelled")])
            }
            Gesture::Pan { .. } | Gesture::Idle => EditorOutcome::default(),
        }
    }
}

/// Whether a press at `grab` with the pointer at `point` now is a click and no drag yet.
fn is_click(
    view: &ViewTransform,
    config: &EditorConfig,
    grab: CanvasPoint,
    point: CanvasPoint,
) -> bool {
    (point - grab).length() < view.length_to_canvas(config.drag_distance)
}

/// One step of a node drag: the nodes to `targets`, merging with the other steps of the
/// same drag. Nothing if they are there already.
fn drag_step(
    context: &EditorContext<'_>,
    targets: &[(easylabs_ir::NodeId, CanvasPoint)],
    gesture: u64,
) -> EditorOutcome {
    let doc = context.doc;
    if targets
        .iter()
        .all(|(node, to)| doc.position(node) == Some(*to))
    {
        return EditorOutcome::default();
    }
    match doc.plan_move(targets) {
        Ok(edit) => {
            let label = EditLabel::MoveNodes {
                count: targets.len(),
            };
            let entry = Entry {
                edit,
                label,
                merge: Some(MergeKey::Drag(gesture)),
            };
            EditorOutcome::change(entry, Vec::new())
        }
        Err(error) => EditorOutcome::say(vec![refused(&error)]),
    }
}
