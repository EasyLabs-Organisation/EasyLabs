//! The menu of the canvas: a right click offers what can be done to what is under the pointer,
//! each line with the key that does the same. A key, or the search, opens it for what is chosen.

use super::DesignArea;
use super::look::Icon;
use super::widgets::{MenuRow, menu_ui, menu_width};
use crate::UiTexts;
use crate::areas::{AreaContext, AreaView as _};
use easylabs_egui_kit::Icon as KitIcon;
use easylabs_graph_model::{CanvasPoint, EditorCommand, Focus, HitTarget};
use easylabs_graph_view::{Projection, canvas_id};
use easylabs_ir::NodeId;
use easylabs_workbench::ActionId;
use egui::{Align, Context, Id, Layout, Popup, PopupKind, Pos2, Rect, SetOpenCommand, Ui};

/// A menu that is open on the canvas.
pub struct CanvasMenu {
    /// What it is for.
    target: HitTarget,
    /// Where it was opened, on the canvas.
    at: CanvasPoint,
    /// The same place in the window.
    place: Pos2,
    /// Its own id: a menu opened while another one is open is a new one.
    id: Id,
    /// Whether it opens in this frame.
    opening: bool,
    /// Whether its first line still waits for the keyboard: a key or the search opened it.
    focus_first: bool,
}

/// What a line of the menu does.
enum Act {
    /// A block is searched for that goes behind this node.
    InsertAfter(NodeId),
    /// A block is searched for that goes to this place, or into the wire in focus.
    Insert(Option<CanvasPoint>),
    /// A command of the canvas.
    Command(EditorCommand),
    /// One of the rarer tools of the toolbar.
    Tool(ActionId),
}

/// The node `target` belongs to.
fn node_of(target: &HitTarget) -> Option<&NodeId> {
    match target {
        HitTarget::NodeHeader(node) | HitTarget::NodeBody(node) => Some(node),
        HitTarget::InputPort(port) | HitTarget::OutputPort(port) => Some(port.node()),
        _ => None,
    }
}

impl DesignArea {
    /// Opens the menu for `target`, which is at `at` on the canvas, beside the pointer.
    pub(super) fn open_canvas_menu(&mut self, target: HitTarget, at: CanvasPoint, ui: &Context) {
        if let Some(place) = ui.pointer_latest_pos() {
            self.show_canvas_menu(target, at, place, false, ui);
        }
    }

    /// Opens the menu as a key or the search asks for it, on the canvas drawn in `canvas`: for
    /// the wire in focus, or beside the chosen node (the one in focus if it is among the chosen,
    /// else the first of them, or with none chosen the one in focus), or else for the canvas in
    /// its middle. Its first line has the keyboard.
    pub(super) fn open_canvas_menu_by_key(
        &mut self,
        projection: &Projection,
        canvas: Rect,
        ui: &Context,
    ) {
        let Some(session) = self.session() else {
            return;
        };
        let selection = &session.state.selection;
        let focused = match &session.state.focus {
            Focus::Node(node) => Some(node),
            Focus::Port(port) => Some(port.node()),
            _ => None,
        };
        let node = focused
            .filter(|node| selection.is_empty() || selection.contains(node))
            .or_else(|| selection.iter().next());
        let target = match (&session.state.focus, node) {
            (Focus::Wire(wire), _) => HitTarget::Wire(wire.clone()),
            (_, Some(node)) => HitTarget::NodeBody(node.clone()),
            _ => HitTarget::Empty,
        };
        let geometry = node_of(&target).and_then(|node| session.cache.node(node));
        let place = geometry.map_or_else(
            || canvas.center(),
            |geometry| canvas.clamp(projection.rect_to_display(geometry.rect).center()),
        );
        let at = projection.to_canvas(place);
        self.show_canvas_menu(target, at, place, true, ui);
    }

    /// Opens the menu for `target` at `place` in the window; `by_key` gives its first line the
    /// keyboard. Its lines work on what is chosen, so what it is opened for is chosen: a port
    /// stands for its node.
    fn show_canvas_menu(
        &mut self,
        target: HitTarget,
        at: CanvasPoint,
        place: Pos2,
        by_key: bool,
        ui: &Context,
    ) {
        let Some(session) = self.session_mut() else {
            return;
        };
        if let Some(node) = node_of(&target) {
            if !session.state.selection.contains(node) {
                session.state.selection.set([node.clone()]);
            }
            session.state.focus = Focus::Node(node.clone());
        } else if let HitTarget::Wire(wire) = &target {
            session.state.focus = Focus::Wire(wire.clone());
        }
        // While the menu is open the arrow keys move in it, not on the canvas.
        let canvas = canvas_id(&session.doc.graph().name);
        ui.memory_mut(|memory| memory.surrender_focus(canvas));
        self.menus_opened = self.menus_opened.wrapping_add(1);
        self.menu = Some(CanvasMenu {
            target,
            at,
            place,
            id: Id::unique("easylabs.design.canvas_menu").with(self.menus_opened),
            opening: true,
            focus_first: by_key,
        });
    }

    /// Draws the menu while it is open and does what was chosen in it. Once it is closed the
    /// canvas has the keyboard again, unless a field takes it.
    pub(super) fn canvas_menu_ui(&mut self, ui: &Ui, ctx: &mut AreaContext<'_>) {
        let Some(menu) = &mut self.menu else {
            return;
        };
        let opening = std::mem::take(&mut menu.opening);
        let focus_first = menu.focus_first;
        let (id, place, at, target) = (menu.id, menu.place, menu.at, menu.target.clone());
        let lines = self.canvas_menu_lines(&target, at, ctx.texts);
        let (mut acts, rows): (Vec<Act>, Vec<MenuRow>) = lines.into_iter().unzip();
        let mut focused = false;
        let chosen = Popup::new(id, ui.ctx().clone(), place, ui.layer_id())
            .kind(PopupKind::Menu)
            .layout(Layout::top_down_justified(Align::Min))
            .accessible_name(ctx.texts.text("design.menu.name"))
            .open_memory(opening.then_some(SetOpenCommand::Bool(true)))
            .width(menu_width(ui, &rows))
            .show(|ui| {
                // Not while the menu is only measured: its lines cannot take the keyboard then.
                if focus_first && !ui.is_sizing_pass() {
                    let first = ui.next_auto_id();
                    ui.memory_mut(|memory| memory.request_focus(first));
                    focused = true;
                }
                menu_ui(ui, &rows)
            })
            .and_then(|shown| shown.inner);
        if focused && let Some(menu) = &mut self.menu {
            menu.focus_first = false;
        }
        if chosen.is_none() && Popup::is_id_open(ui.ctx(), id) {
            return;
        }
        self.menu = None;
        let act = chosen.map(|index| acts.swap_remove(index));
        // The search for blocks and the field for a name take the keyboard themselves.
        let takes_keyboard = matches!(
            act,
            Some(Act::InsertAfter(_) | Act::Insert(_) | Act::Command(EditorCommand::Rename))
        );
        if !takes_keyboard && let Some(session) = self.session() {
            let canvas = canvas_id(&session.doc.graph().name);
            ui.ctx().memory_mut(|memory| memory.request_focus(canvas));
        }
        match act {
            Some(Act::InsertAfter(node)) => {
                if let Some(session) = self.session_mut() {
                    session.state.selection.set([node]);
                }
                self.search_blocks(None, ctx);
            }
            Some(Act::Insert(at)) => self.search_blocks(at, ctx),
            Some(Act::Command(command)) => self.run_command(command, ui.ctx(), ctx),
            Some(Act::Tool(tool)) => {
                self.run_action(tool, ctx);
            }
            None => {}
        }
    }

    /// The lines of the menu for `target` at `at`, each with what it does.
    fn canvas_menu_lines(
        &self,
        target: &HitTarget,
        at: CanvasPoint,
        texts: &UiTexts,
    ) -> Vec<(Act, MenuRow)> {
        let line = |act: Act, icon: Icon, text: &str, action: ActionId| {
            let row = MenuRow {
                key: self.key_of(action, texts),
                ..MenuRow::new(icon, texts.text(text))
            };
            (act, row)
        };
        let kit = Icon::Kit;
        let command = |command: EditorCommand, icon: Icon, text: &str, action: ActionId| {
            line(Act::Command(command), icon, text, action)
        };
        let insert = |act: Act, text: &str| line(act, kit(KitIcon::Add), text, ActionId::AddNode);
        let tool =
            |tool: ActionId, icon: Icon| line(Act::Tool(tool), icon, tool.title().key(), tool);
        let chosen = self
            .session()
            .map_or(0, |session| session.state.selection.len());
        if let Some(node) = node_of(target) {
            let mut lines = vec![
                insert(Act::InsertAfter(node.clone()), "design.menu.insert_after"),
                command(
                    EditorCommand::Rename,
                    kit(KitIcon::Rename),
                    "design.inspector.rename",
                    ActionId::RenameNode,
                ),
                command(
                    EditorCommand::Duplicate,
                    kit(KitIcon::Copy),
                    "design.inspector.duplicate",
                    ActionId::DuplicateSelection,
                ),
            ];
            if chosen > 1 {
                lines.push(tool(ActionId::GroupSelection, Icon::Group));
            }
            let (act, delete) = command(
                EditorCommand::Delete,
                kit(KitIcon::Delete),
                "design.inspector.delete",
                ActionId::DeleteSelection,
            );
            let apart = true;
            lines.push((act, MenuRow { apart, ..delete }));
            return lines;
        }
        if matches!(target, HitTarget::Wire(_)) {
            return vec![
                insert(Act::Insert(None), "design.menu.insert_between"),
                command(
                    EditorCommand::Delete,
                    kit(KitIcon::Close),
                    "design.menu.disconnect",
                    ActionId::DeleteSelection,
                ),
            ];
        }
        let graph = self.session().map(|session| session.doc.graph());
        let some = graph.is_some_and(|graph| !graph.nodes.is_empty());
        let mut lines = vec![insert(Act::Insert(Some(at)), "design.menu.add_here")];
        if some {
            lines.push(command(
                EditorCommand::SelectAll,
                kit(KitIcon::Check),
                "design.menu.select_all",
                ActionId::SelectAll,
            ));
            let (act, arrange) = tool(ActionId::Arrange, Icon::Arrange);
            let enabled = self.work.arranging.is_none();
            lines.push((act, MenuRow { enabled, ..arrange }));
            lines.push(command(
                EditorCommand::FitView,
                Icon::Fit,
                "design.menu.show_all",
                ActionId::FitView,
            ));
        }
        lines
    }
}
