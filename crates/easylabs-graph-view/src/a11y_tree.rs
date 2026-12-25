//! The canvas in the accessibility tree.
//!
//! The canvas is one stop in the Tab order: a group named after the graph. Inside it every
//! open group of nodes is a group holding its nodes and inner groups, every node is a group
//! with its ports as buttons, every wire and every place of the model output node is a
//! button, a collapsed group of nodes is a group, and the overview map is an image. The
//! element the editor has in focus is the active descendant of the canvas, so a screen
//! reader follows the focus inside the canvas.
//!
//! The place of an element in the window is the part of its rectangle that is in sight. An
//! element out of sight has none: something else stands where it would be, and a program
//! that clicks there for a person would hit that ([`set_place`]). Such a program can click on
//! every element itself, in sight or not; then it is chosen as by a click with the pointer
//! and comes into sight, and a collapsed group opens ([`clicked`]).
//!
//! A large graph (at least [`ViewSettings::a11y_full_below`](crate::ViewSettings) nodes)
//! puts only what lies in sight, with [`ViewSettings::a11y_margin`](crate::ViewSettings)
//! around it, into the tree, and the focus always; when the view shows blocks only, its
//! ports and wires are left out except the one in focus. Every element costs a child `Ui`
//! in egui, and a tree of thousands of them took longer than a frame. The arrow keys and
//! the search reach every node: they move the focus and the view, and so the tree.
//!
//! The names and descriptions come from the graph model; this module only places them.
//! They are kept between frames ([`Descriptions`]) and made anew only where something
//! changed.

use crate::a11y_cache::{Descriptions, ElementKey};
use crate::group_texts::blocks_in;
use crate::groups::{box_name, frame_name};
use crate::scene::Scene;
use crate::wire_path::display_path;
use easylabs_egui_kit::a11y;
use easylabs_graph_model::{
    DetailLevel, Focus, GraphDoc, PortAddr, PortCatalog, WireId, describe_canvas, describe_node,
    describe_port_in, describe_slot, describe_wire, ports_of_node,
};
use easylabs_ir::NodeId;
use egui::accesskit::{Action, Role, TreeId};
use egui::{Context, Event, Id, Rect, Ui, UiBuilder, Vec2};
use std::collections::HashSet;

/// The element of a node.
pub(crate) fn node_item(canvas: Id, node: &NodeId) -> Id {
    canvas.with(("node", node))
}

fn port_item(canvas: Id, port: &PortAddr) -> Id {
    canvas.with(("port", port))
}

fn wire_item(canvas: Id, wire: &WireId) -> Id {
    canvas.with(("wire", wire))
}

fn slot_item(canvas: Id, position: usize) -> Id {
    canvas.with(("slot", position))
}

fn group_item(canvas: Id, group: &str) -> Id {
    canvas.with(("group", group))
}

/// What an element stands for that assistive technology clicked on.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Chosen {
    /// A node, a port, a wire or a place of the model output node.
    Element(Focus),
    /// The collapsed group of this id.
    ClosedGroup(String),
}

/// What assistive technology clicked on in this frame, inside `canvas`.
pub(crate) fn clicked(
    ctx: &Context,
    canvas: Id,
    doc: &GraphDoc,
    catalog: &PortCatalog,
) -> Vec<Chosen> {
    let items: Vec<_> = ctx.input(|input| {
        let requests = input.events.iter().filter_map(|event| match event {
            Event::AccessKitActionRequest(request) => Some(request),
            _ => None,
        });
        requests
            .filter(|request| {
                request.action == Action::Click && request.target_tree == TreeId::ROOT
            })
            .map(|request| request.target_node)
            .collect()
    });
    items
        .into_iter()
        .filter_map(|item| chosen(canvas, doc, catalog, |id| id.accesskit_id() == item))
        .collect()
}

/// What the element of `canvas` stands for whose id `is` knows.
fn chosen(
    canvas: Id,
    doc: &GraphDoc,
    catalog: &PortCatalog,
    is: impl Fn(Id) -> bool,
) -> Option<Chosen> {
    for node in &doc.graph().nodes {
        if is(node_item(canvas, &node.id)) {
            return Some(Chosen::Element(Focus::Node(node.id.clone())));
        }
        let mut ports = ports_of_node(doc, catalog, &node.id).into_iter();
        if let Some(port) = ports.find(|port| is(port_item(canvas, port))) {
            return Some(Chosen::Element(Focus::Port(port)));
        }
    }
    let mut wires = doc.wires().into_iter().map(|wire| wire.id);
    if let Some(wire) = wires.find(|wire| is(wire_item(canvas, wire))) {
        return Some(Chosen::Element(Focus::Wire(wire)));
    }
    let mut slots = 0..=doc.graph().outputs.len();
    if let Some(position) = slots.find(|position| is(slot_item(canvas, *position))) {
        return Some(Chosen::Element(Focus::OutputSlot(position)));
    }
    let mut closed = doc.groups().iter().filter(|group| group.collapsed);
    closed
        .find(|group| is(group_item(canvas, &group.id)))
        .map(|group| Chosen::ClosedGroup(group.id.clone()))
}

/// Says that the element `item` answers a click ([`clicked`]).
fn offer_click(ctx: &Context, item: Id) {
    ctx.accesskit_node_builder(item, |node| node.add_action(Action::Click));
}

/// Gives the element `item`, drawn at `rect`, its place in the window: what of it lies in
/// `shown`, the part of the view that is in sight; none if nothing does.
pub(crate) fn set_place(ctx: &Context, item: Id, rect: Rect, shown: Rect) {
    let seen = rect.intersect(shown);
    if seen.is_positive() {
        a11y::set_bounds(ctx, item, seen);
    } else {
        ctx.accesskit_node_builder(item, |node| node.clear_bounds());
    }
}

/// The element that stands for the focus of the editor, if it is in the tree.
fn focus_item(scene: &Scene<'_>, canvas: Id) -> Option<Id> {
    let hidden_in = |node: &NodeId| {
        let group_box = scene.groups.box_of(node)?;
        let group = scene.doc.groups().get(group_box.index)?;
        Some(group_item(canvas, &group.id))
    };
    match &scene.state.focus {
        Focus::None => None,
        Focus::Node(node) => Some(hidden_in(node).unwrap_or_else(|| node_item(canvas, node))),
        Focus::Port(port) => {
            Some(hidden_in(port.node()).unwrap_or_else(|| port_item(canvas, port)))
        }
        // A wire inside a collapsed group has no shape and no element.
        Focus::Wire(wire) => scene
            .cache
            .wire(wire)
            .is_some()
            .then(|| wire_item(canvas, wire)),
        Focus::OutputSlot(position) => Some(slot_item(canvas, *position)),
    }
}

/// A square of `reach` around a point of the window.
fn around(at: egui::Pos2, reach: f32) -> Rect {
    Rect::from_center_size(at, Vec2::splat(2.0 * reach))
}

/// What goes into the tree in this frame.
struct Tree<'s, 'a> {
    scene: &'s Scene<'a>,
    canvas: Id,
    /// The texts kept from earlier frames.
    texts: &'s mut Descriptions,
    /// The nodes that get an element.
    nodes: HashSet<NodeId>,
    /// Whether the ports and wires outside the focus are left out.
    sparse: bool,
    /// The part of the window the tree covers; `None`: all of it.
    area: Option<Rect>,
    /// The elements written so far.
    written: usize,
}

impl Tree<'_, '_> {
    /// One element: a child of `parent` with `role`, the name and description `found`, drawn
    /// at `rect`. Its own children are added by `children`.
    fn element(
        &mut self,
        parent: &mut Ui,
        item: Id,
        role: Role,
        found: (String, String),
        rect: Rect,
        children: impl FnOnce(&mut Self, &mut Ui),
    ) {
        let (name, details) = found;
        let builder = UiBuilder::new()
            .scope_id(item)
            .max_rect(rect)
            .accessibility_role(role)
            .accessibility_label(easylabs_egui_kit::display::one_line(&name));
        {
            let mut child = parent.new_child(builder);
            children(self, &mut child);
        }
        // After the child `Ui` is closed: closing it registers its laid-out size, not this
        // place.
        let ctx = parent.ctx();
        a11y::name(ctx, item, &name, Some(&details));
        set_place(ctx, item, rect, self.scene.painter.clip_rect());
        self.written += 1;
    }

    /// The texts of `key`: kept, or made with `describe` and translated.
    fn texts_of(
        &mut self,
        key: ElementKey,
        describe: impl FnOnce() -> Option<easylabs_graph_model::Description>,
    ) -> Option<(String, String)> {
        let texts = self.scene.texts;
        self.texts
            .get(key, || describe().map(|found| texts.describe(&found)))
    }

    /// The nodes of `group` (`None`: the nodes in no group) that get an element, in the
    /// order of the node list.
    fn direct_nodes(&self, group: Option<&str>) -> Vec<NodeId> {
        let doc = self.scene.doc;
        let mut found: Vec<(usize, NodeId)> = self
            .nodes
            .iter()
            .filter(|node| doc.group_of(node).map(|group| group.id.as_str()) == group)
            .filter_map(|node| Some((doc.node_index(node)?, node.clone())))
            .collect();
        found.sort_unstable_by_key(|(index, _)| *index);
        found.into_iter().map(|(_, node)| node).collect()
    }

    /// The groups inside `parent`, then its nodes.
    fn content(&mut self, ui: &mut Ui, parent: Option<&str>) {
        let scene = self.scene;
        let doc = scene.doc;
        for group in doc.child_groups(parent) {
            let Some(index) = doc.groups().iter().position(|found| found.id == group.id) else {
                continue;
            };
            let Some(rect) = scene.groups.rect_of(index) else {
                continue;
            };
            let holds_focus = scene
                .state
                .focus
                .node()
                .and_then(|node| doc.group_of(node))
                .is_some_and(|inner| {
                    doc.group_chain(&inner.id)
                        .iter()
                        .any(|found| found.id == group.id)
                });
            if self.area.is_some_and(|area| !area.intersects(rect)) && !holds_focus {
                continue;
            }
            let item = group_item(self.canvas, &group.id);
            let key = ElementKey::Group(group.id.clone());
            let found = self.texts.get(key, || {
                let texts = scene.texts;
                let nodes = doc.group_nodes(&group.id);
                if !group.collapsed {
                    let name = frame_name(&group.title, nodes.len());
                    let details = texts.text("graph_view.group.open_details");
                    return Some((texts.render(&name), details));
                }
                // What the box shows, then how to open it; the name says the number of nodes.
                let details = texts.join([
                    blocks_in(doc, scene.catalog, texts, &nodes),
                    group.note.clone().unwrap_or_default(),
                    texts.text("graph_view.group.open_hint"),
                ]);
                Some((texts.render(&box_name(&group.title, nodes.len())), details))
            });
            let Some(found) = found else {
                continue;
            };
            if group.collapsed {
                self.element(ui, item, Role::Group, found, rect, |_, _| ());
                offer_click(ui.ctx(), item);
            } else {
                let id = group.id.clone();
                self.element(ui, item, Role::Group, found, rect, |tree, inner| {
                    tree.content(inner, Some(&id));
                });
            }
        }
        for node in self.direct_nodes(parent) {
            self.node(ui, &node);
        }
    }

    /// A node with its ports.
    fn node(&mut self, ui: &mut Ui, id: &NodeId) {
        let scene = self.scene;
        let (doc, catalog, annotations) = (scene.doc, scene.catalog, scene.annotations);
        let (Some(shape), false) = (scene.cache.node(id), scene.is_hidden(id)) else {
            return;
        };
        let selected = scene.state.selection.contains(id);
        let key = ElementKey::Node(id.clone());
        let Some(found) = self.texts_of(key, || {
            describe_node(doc, catalog, annotations, id, selected)
        }) else {
            return;
        };
        let item = node_item(self.canvas, id);
        let rect = scene.projection.rect_to_display(shape.rect);
        let reach = scene.scaled(scene.cache.metrics().port_hit_radius);
        self.element(ui, item, Role::Group, found, rect, |tree, inner| {
            for port in ports_of_node(doc, catalog, id) {
                if tree.sparse && scene.state.focus != Focus::Port(port.clone()) {
                    continue;
                }
                let Some(at) = scene.cache.port_position(&port) else {
                    continue;
                };
                let key = ElementKey::Port(port.clone());
                let Some(found) = tree.texts_of(key, || {
                    describe_port_in(doc, catalog, annotations, scene.cache, &port)
                }) else {
                    continue;
                };
                let place = around(scene.projection.to_display(at), reach);
                let port_id = port_item(tree.canvas, &port);
                tree.element(inner, port_id, Role::Button, found, place, |_, _| ());
                offer_click(inner.ctx(), port_id);
            }
        });
        ui.ctx()
            .accesskit_node_builder(item, |builder| builder.set_selected(selected));
        offer_click(ui.ctx(), item);
    }

    /// The wires that get an element.
    fn wires(&mut self, ui: &mut Ui) {
        let scene = self.scene;
        let focused = match &scene.state.focus {
            Focus::Wire(wire) => Some(wire.clone()),
            _ => None,
        };
        let mut wires: Vec<WireId> = match self.area {
            _ if self.sparse => Vec::new(),
            None => scene.doc.wires().into_iter().map(|wire| wire.id).collect(),
            Some(area) => scene
                .cache
                .visible_wires(scene.projection.rect_to_canvas(area)),
        };
        if let Some(focused) = focused
            && !wires.contains(&focused)
        {
            wires.push(focused);
        }
        let radius = scene.scaled(scene.theme.metrics().radius_l);
        let slack = scene.config.wire_hit_tolerance / 2.0;
        for wire in wires {
            let Some(geometry) = scene.cache.wire(&wire) else {
                continue;
            };
            let key = ElementKey::Wire(wire.clone());
            let Some(found) =
                self.texts_of(key, || describe_wire(scene.doc, scene.annotations, &wire))
            else {
                continue;
            };
            let path = display_path(
                &scene.projection,
                scene.settings,
                (geometry.from, geometry.to),
                geometry.lane,
                radius,
            );
            let rect = Rect::from_points(&path).expand(slack);
            let item = wire_item(self.canvas, &wire);
            self.element(ui, item, Role::Button, found, rect, |_, _| ());
            offer_click(ui.ctx(), item);
        }
    }

    /// The model output node with its places.
    fn output(&mut self, ui: &mut Ui) {
        let scene = self.scene;
        let Some(output) = scene.cache.output_node() else {
            return;
        };
        let rect = scene.projection.rect_to_display(output.rect);
        let focus_here = matches!(scene.state.focus, Focus::OutputSlot(_));
        if self.area.is_some_and(|area| !area.intersects(rect)) && !focus_here {
            return;
        }
        let name = scene.texts.text("graph_view.output_node.name");
        let reach = scene.scaled(scene.cache.metrics().port_hit_radius);
        let item = self.canvas.with("output");
        self.element(
            ui,
            item,
            Role::Group,
            (name, String::new()),
            rect,
            |tree, inner| {
                for (position, at) in output.slots.iter().enumerate() {
                    let key = ElementKey::Slot(position);
                    let Some(found) = tree.texts_of(key, || {
                        describe_slot(scene.doc, scene.annotations, position)
                    }) else {
                        continue;
                    };
                    let place = around(scene.projection.to_display(*at), reach);
                    let slot = slot_item(tree.canvas, position);
                    tree.element(inner, slot, Role::Button, found, place, |_, _| ());
                    offer_click(inner.ctx(), slot);
                }
            },
        );
    }
}

/// The nodes that get an element: all of them in a small graph, else those in `area` and
/// the one in focus.
fn chosen_nodes(scene: &Scene<'_>, area: Option<Rect>) -> HashSet<NodeId> {
    let mut nodes: HashSet<NodeId> = match area {
        None => scene
            .doc
            .graph()
            .nodes
            .iter()
            .map(|node| node.id.clone())
            .collect(),
        Some(area) => scene
            .cache
            .visible_nodes(scene.projection.rect_to_canvas(area))
            .into_iter()
            .collect(),
    };
    nodes.extend(scene.state.focus.node().cloned());
    nodes
}

/// What [`write`] put into the tree.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct Written {
    /// The elements below the canvas.
    pub(crate) elements: usize,
    /// The elements whose texts were made in this frame.
    pub(crate) described: usize,
}

/// Writes the canvas and its elements into the tree. `ui` is the `Ui` the canvas is in,
/// `canvas` the id of the canvas widget, `minimap` where the overview map is, `texts` the
/// texts kept from the last frame.
pub(crate) fn write(
    ui: &mut Ui,
    scene: &Scene<'_>,
    canvas: Id,
    minimap: Option<Rect>,
    texts: &mut Descriptions,
) -> Written {
    // One child `Ui` in every frame, so that the widgets after the canvas keep their ids
    // whatever the graph holds.
    let builder = UiBuilder::new()
        .max_rect(scene.rect)
        .accessibility_parent(canvas);
    let mut root = ui.new_child(builder);
    let ctx = ui.ctx().clone();
    if ctx.accesskit_node_builder(canvas, |_| ()).is_none() {
        return Written::default();
    }
    let words = scene.texts;
    texts.begin(
        scene.doc,
        scene.annotations,
        scene.catalog,
        words.language(),
    );
    let found = texts.get(ElementKey::Canvas, || {
        let (name, details) = words.describe(&describe_canvas(scene.doc, scene.annotations));
        Some((
            name,
            words.join([details, words.text("graph_view.canvas.hint")]),
        ))
    });
    let (name, description) = found.unwrap_or_default();
    let active = focus_item(scene, canvas);
    ctx.accesskit_node_builder(canvas, |node| {
        node.set_role(Role::Group);
        // The name of the document comes from outside.
        node.set_label(easylabs_egui_kit::display::one_line(&name));
        node.set_description(easylabs_egui_kit::display::one_line(&description));
        match active {
            Some(item) => node.set_active_descendant(item.accesskit_id()),
            None => node.clear_active_descendant(),
        }
    });
    let limited = scene.doc.graph().nodes.len() >= scene.settings.a11y_full_below;
    let margin = scene.settings.a11y_margin.max(0.0);
    let area = limited.then(|| scene.rect.expand2(scene.rect.size() * margin));
    let mut tree = Tree {
        scene,
        canvas,
        texts,
        nodes: chosen_nodes(scene, area),
        sparse: limited && scene.detail == DetailLevel::BlocksOnly,
        area,
        written: 0,
    };
    tree.content(&mut root, None);
    tree.wires(&mut root);
    tree.output(&mut root);
    if let Some(map) = minimap {
        let name = words.text("graph_view.minimap.name");
        let hint = words.text("graph_view.minimap.description");
        let item = canvas.with("minimap");
        tree.element(&mut root, item, Role::Image, (name, hint), map, |_, _| ());
    }
    Written {
        elements: tree.written,
        described: tree.texts.made(),
    }
}
