//! The panes of the area shown, docked with `egui_tiles`.
//!
//! The arrangement is kept as a [`DockLayout`] in the settings; here it becomes a tree of
//! tiles and back. Simple: the fixed arrangement of the area, nothing can be moved.
//! Expert: the saved arrangement of the area; panes can be dragged by their header, split,
//! grouped and resized, and every change is written back. Below
//! [`NARROW_BREAKPOINT`] or [`LOW_BREAKPOINT`] the panes are tabs, whatever the arrangement;
//! they never take more height than the room the frame leaves them, and what does not fit
//! scrolls inside its pane.

use crate::{AreaContext, AreaView, UiTexts, pane_title};
use easylabs_egui_kit::{fit, focus, page, pane, pane_below_tab, pane_without_header, theme_of};
use easylabs_theme::Role as ColorRole;
use easylabs_workbench::{Area, DockLayout, PaneKind, SplitDir};
use egui::style::ScrollAnimation;
use egui::{Color32, Id, Response, Sense, Stroke, Style, TextStyle, Ui, Visuals};
use egui_tiles::{
    Behavior, Container, EditAction, Linear, LinearDir, ResizeState, SimplificationOptions,
    TabState, Tabs, Tile, TileId, Tiles, Tree, UiResponse,
};
use std::cell::Cell;
use std::collections::BTreeMap;

/// Below this width of the window the panes of an area are shown as tabs.
pub const NARROW_BREAKPOINT: f32 = 780.0;

/// Below this height of the room for the panes they are shown as tabs too: panes one above
/// the other would each get too little.
pub const LOW_BREAKPOINT: f32 = 300.0;

/// The least height of a row of tabs above the only pane shown.
pub const TAB_ROW_HEIGHT: f32 = 24.0;

/// How the panes are shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum DockMode {
    /// The fixed arrangement.
    Simple,
    /// The arrangement of the user, which can be changed.
    Expert,
    /// One pane at a time, as tabs, in a narrow window.
    Narrow,
}

/// The tree of tiles for `layout`.
pub fn tree_from_layout(id: Id, layout: &DockLayout) -> Tree<PaneKind> {
    let mut tiles = Tiles::default();
    let root = insert(&mut tiles, layout);
    Tree::new(id, root, tiles)
}

fn insert(tiles: &mut Tiles<PaneKind>, layout: &DockLayout) -> TileId {
    match layout {
        DockLayout::Pane(kind) => tiles.insert_pane(*kind),
        DockLayout::Split { dir, children } => {
            let parts: Vec<(TileId, f32)> = children
                .iter()
                .map(|(child, share)| (insert(tiles, child), *share))
                .collect();
            let dir = match dir {
                SplitDir::Horizontal => LinearDir::Horizontal,
                SplitDir::Vertical => LinearDir::Vertical,
            };
            let mut linear = Linear::new(dir, parts.iter().map(|(id, _)| *id).collect());
            for (id, share) in parts {
                linear.shares.set_share(id, share);
            }
            tiles.insert_container(linear)
        }
        DockLayout::Tabs { children, active } => {
            let ids: Vec<TileId> = children.iter().map(|child| insert(tiles, child)).collect();
            let mut tabs = Tabs::new(ids.clone());
            if let Some(shown) = ids.get(*active) {
                tabs.set_active(*shown);
            }
            tiles.insert_container(tabs)
        }
    }
}

/// The arrangement a tree of tiles shows; `None` if it shows no pane.
pub fn layout_from_tree(tree: &Tree<PaneKind>) -> Option<DockLayout> {
    read(&tree.tiles, tree.root()?)
}

fn read(tiles: &Tiles<PaneKind>, id: TileId) -> Option<DockLayout> {
    match tiles.get(id)? {
        Tile::Pane(kind) => Some(DockLayout::Pane(*kind)),
        Tile::Container(Container::Linear(linear)) => {
            let children: Vec<(DockLayout, f32)> = linear
                .children
                .iter()
                .filter_map(|child| {
                    let share = linear.shares[*child];
                    let share = if share.is_finite() && share > 0.0 {
                        share
                    } else {
                        1.0
                    };
                    Some((read(tiles, *child)?, share))
                })
                .collect();
            let dir = match linear.dir {
                LinearDir::Horizontal => SplitDir::Horizontal,
                LinearDir::Vertical => SplitDir::Vertical,
            };
            single_or(children, |children| DockLayout::Split { dir, children })
        }
        Tile::Container(Container::Tabs(tabs)) => {
            let mut active = 0;
            let mut children = Vec::new();
            for child in &tabs.children {
                if let Some(layout) = read(tiles, *child) {
                    if tabs.active == Some(*child) {
                        active = children.len();
                    }
                    children.push(layout);
                }
            }
            match children.len() {
                0 => None,
                1 => children.pop(),
                _ => Some(DockLayout::Tabs { children, active }),
            }
        }
        Tile::Container(container) => {
            let children: Vec<(DockLayout, f32)> = container
                .children()
                .filter_map(|child| Some((read(tiles, *child)?, 1.0)))
                .collect();
            single_or(children, |children| DockLayout::Split {
                dir: SplitDir::Horizontal,
                children,
            })
        }
    }
}

fn single_or(
    mut children: Vec<(DockLayout, f32)>,
    make: impl FnOnce(Vec<(DockLayout, f32)>) -> DockLayout,
) -> Option<DockLayout> {
    match children.len() {
        0 => None,
        1 => children.pop().map(|(layout, _)| layout),
        _ => Some(make(children)),
    }
}

/// The trees of tiles shown so far, by area and mode, each with the arrangement it was
/// made from. A tree is made again only when its arrangement changed from outside.
#[derive(Default)]
pub struct DockTrees {
    trees: BTreeMap<(Area, DockMode), (DockLayout, Tree<PaneKind>)>,
    /// The pane of an area last asked for with [`show`](Self::show), until the area is drawn: it can
    /// be asked for before the area was ever on screen, or while its tree is about to be made anew.
    wanted: BTreeMap<Area, PaneKind>,
}

impl std::fmt::Debug for DockTrees {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let shown: Vec<&(Area, DockMode)> = self.trees.keys().collect();
        formatter
            .debug_struct("DockTrees")
            .field("trees", &shown)
            .finish()
    }
}

impl DockTrees {
    /// The tree of `area` in `mode` for `layout`.
    pub fn tree(&mut self, area: Area, mode: DockMode, layout: &DockLayout) -> &mut Tree<PaneKind> {
        let entry = self.trees.entry((area, mode)).or_insert_with(|| {
            let id = tree_id(area, mode);
            (layout.clone(), tree_from_layout(id, layout))
        });
        if entry.0 != *layout {
            *entry = (
                layout.clone(),
                tree_from_layout(tree_id(area, mode), layout),
            );
        }
        if let Some(pane) = self.wanted.remove(&area) {
            bring_to_front(&mut entry.1, pane);
        }
        &mut entry.1
    }

    /// Brings `pane` to the front of its area wherever a tab can hide it: in a narrow or low
    /// window, where all panes are tabs, and in a group of panes that share one place. The
    /// arrangement in the settings stays as it is.
    pub fn show(&mut self, pane: PaneKind) {
        let area = pane.area();
        for ((shown, _), (_, tree)) in &mut self.trees {
            if *shown == area {
                bring_to_front(tree, pane);
            }
        }
        self.wanted.insert(area, pane);
    }

    /// Notes that the tree of `area` in `mode` now shows `layout`, after the user changed it.
    pub fn remember(&mut self, area: Area, mode: DockMode, layout: DockLayout) {
        if let Some(entry) = self.trees.get_mut(&(area, mode)) {
            entry.0 = layout;
        }
    }
}

/// Shows the tab of `pane` in `tree`, wherever tabs hide it.
fn bring_to_front(tree: &mut Tree<PaneKind>, pane: PaneKind) {
    tree.make_active(|_, tile| matches!(tile, Tile::Pane(kind) if *kind == pane));
}

fn tree_id(area: Area, mode: DockMode) -> Id {
    let mode = match mode {
        DockMode::Simple => "simple",
        DockMode::Expert => "expert",
        DockMode::Narrow => "narrow",
    };
    Id::unique("easylabs.dock").with(area.name()).with(mode)
}

/// The panes of `layout` as tabs. The first one is shown, and of the area Design the graph: whoever
/// goes there wants to see the model, and the list of the blocks before it only serves that.
pub fn as_tabs(layout: &DockLayout) -> DockLayout {
    let panes = layout.panes();
    let graph = panes.iter().position(|pane| *pane == PaneKind::Graph);
    DockLayout::Tabs {
        children: panes.into_iter().map(DockLayout::Pane).collect(),
        active: graph.unwrap_or(0),
    }
}

/// The tiles of `tree` that stand below a tab with their title.
pub fn below_tabs(tree: &Tree<PaneKind>) -> Vec<TileId> {
    tree.tiles
        .tiles()
        .filter_map(|tile| match tile {
            Tile::Container(Container::Tabs(tabs)) => Some(&tabs.children),
            _ => None,
        })
        .flatten()
        .copied()
        .collect()
}

/// Draws the panes of an area: connects the tree of tiles to the view of the area.
pub struct PaneHost<'a, 'b> {
    /// The view of the area shown.
    pub view: &'a mut dyn AreaView,
    /// What the view gets while it draws.
    pub ctx: &'a mut AreaContext<'b>,
    /// Whether panes can be moved and resized (Expert).
    pub movable: bool,
    /// Set when the user changed the arrangement.
    pub edited: bool,
    /// The panes below a tab, which shows their title ([`below_tabs`]).
    pub below_tabs: Vec<TileId>,
    /// The least height of a row of tabs: beside other panes that of their headers, so that
    /// they end in one line.
    pub tab_row: f32,
    /// What stands above the content of the pane shown and scrolls along with it, where there
    /// is no room for it above the panes.
    pub above: Option<&'a mut dyn FnMut(&mut Ui)>,
    /// The tab of a pane that is shown, noted while its colours are asked for: egui_tiles does
    /// not say it anywhere else.
    pub front_tab: Cell<Option<TileId>>,
}

impl PaneHost<'_, '_> {
    fn texts(&self) -> &UiTexts {
        self.ctx.texts
    }
}

impl Behavior<PaneKind> for PaneHost<'_, '_> {
    fn pane_ui(&mut self, ui: &mut Ui, tile_id: TileId, kind: &mut PaneKind) -> UiResponse {
        let kind = *kind;
        let below_tab = self.below_tabs.contains(&tile_id);
        let title = pane_title(kind, self.texts());
        let status = self.view.pane_status(kind, self.texts());
        let view = &mut *self.view;
        let ctx = &mut *self.ctx;
        let above = self.above.take();
        let salt = ("easylabs.pane", kind.name());
        let body = |ui: &mut Ui| {
            if let Some(above) = above {
                let room = ui.available_height();
                above(ui);
                page::offer_height(ui, room);
            }
            view.pane_ui(ui, kind, ctx);
        };
        let shown = if below_tab {
            pane_below_tab(ui, salt, &title, &status, body)
        } else if !self.movable && kind == PaneKind::Templates {
            // Every page of the main pane of Start begins with a title of its own.
            pane_without_header(ui, salt, &title, &status, body)
        } else {
            pane(ui, salt, &title, &status, body)
        };
        // The header of a low pane scrolls along; out of view there is nothing to drag. A pane
        // without one is dragged by its tab.
        if !self.movable || !shown.header.is_positive() {
            return UiResponse::None;
        }
        let hint = self.texts().text("pane.move_hint");
        let handle = ui
            .interact(
                shown.header,
                Id::unique("easylabs.pane_drag").with(kind.name()),
                Sense::drag(),
            )
            .on_hover_text(hint);
        if handle.drag_started() {
            UiResponse::DragStarted
        } else {
            UiResponse::None
        }
    }

    fn tab_title_for_pane(&mut self, kind: &PaneKind) -> egui::WidgetText {
        pane_title(*kind, self.texts()).into()
    }

    /// The row of tabs scrolls without a bar and keeps to itself how far, so the kit cannot
    /// bring a tab into view that the keyboard reaches there. The tab asks for it from inside.
    fn on_tab_button(
        &mut self,
        _tiles: &mut Tiles<PaneKind>,
        tile_id: TileId,
        tab: Response,
    ) -> Response {
        if self.front_tab.get() == Some(tile_id) {
            // A bar below its title marks the pane that is shown.
            let theme = theme_of(&tab.ctx);
            let mut bar = tab.rect;
            bar.min.y = bar.max.y - theme.metrics().strong_stroke;
            tab.ctx
                .layer_painter(tab.layer_id)
                .with_clip_rect(tab.interact_rect)
                .rect_filled(bar, 0.0, theme.color(ColorRole::Accent));
        }
        if focus::arrived(&tab.ctx, tab.id) && tab.interact_rect != tab.rect {
            tab.scroll_to_me_animation(None, ScrollAnimation::none());
            fit::settle(
                &tab.ctx,
                "the row of tabs scrolls to the one with the focus",
            );
        }
        tab
    }

    fn tab_bar_height(&self, style: &Style) -> f32 {
        // Large text makes the row grow, as it does with a button. A whole number, so that the
        // panes below start on a pixel.
        let title = TextStyle::Button.resolve(style).size;
        let button = title + 2.0 * style.spacing.button_padding.y;
        self.tab_row.max(button).ceil()
    }

    /// The ground of the panes, not the grey egui_tiles would mix.
    fn tab_bar_color(&self, visuals: &Visuals) -> Color32 {
        visuals.panel_fill
    }

    /// No tab has a ground or an edge of its own: the one shown has a bar below its title.
    fn tab_bg_color(
        &self,
        _visuals: &Visuals,
        _tiles: &Tiles<PaneKind>,
        tile_id: TileId,
        state: &TabState,
    ) -> Color32 {
        if state.active {
            self.front_tab.set(Some(tile_id));
        }
        Color32::TRANSPARENT
    }

    fn tab_outline_stroke(
        &self,
        _visuals: &Visuals,
        _tiles: &Tiles<PaneKind>,
        _tile_id: TileId,
        _state: &TabState,
    ) -> Stroke {
        Stroke::NONE
    }

    fn tab_text_color(
        &self,
        visuals: &Visuals,
        _tiles: &Tiles<PaneKind>,
        _tile_id: TileId,
        state: &TabState,
    ) -> Color32 {
        if state.active {
            visuals.strong_text_color()
        } else {
            visuals.weak_text_color()
        }
    }

    /// Between two panes runs the line that every edge has. By default it would have the ground
    /// of the row of tabs, which is hardly to be told from that of the panes.
    fn resize_stroke(&self, style: &Style, state: ResizeState) -> Stroke {
        let widgets = &style.visuals.widgets;
        match state {
            ResizeState::Idle => Stroke::new(
                self.gap_width(style),
                widgets.noninteractive.bg_stroke.color,
            ),
            ResizeState::Hovering => widgets.hovered.fg_stroke,
            ResizeState::Dragging => widgets.active.fg_stroke,
        }
    }

    fn is_tile_draggable(&self, _tiles: &Tiles<PaneKind>, _tile_id: TileId) -> bool {
        self.movable
    }

    fn is_container_resizable(&self, _tiles: &Tiles<PaneKind>, _tile_id: TileId) -> bool {
        self.movable
    }

    fn cycle_tabs_with_keyboard(&self) -> bool {
        false
    }

    fn simplification_options(&self) -> SimplificationOptions {
        SimplificationOptions {
            all_panes_must_have_tabs: false,
            ..SimplificationOptions::default()
        }
    }

    fn on_edit(&mut self, action: EditAction) {
        if !matches!(action, EditAction::TileDragged) {
            self.edited = true;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use easylabs_workbench::Arrangement;

    #[test]
    fn every_standard_arrangement_comes_back_from_its_tree() {
        for area in Area::ALL {
            for arrangement in [Arrangement::Simple, Arrangement::Expert] {
                let layout = DockLayout::default_for(area, arrangement);
                let tree = tree_from_layout(Id::unique("test"), &layout);
                assert_eq!(layout_from_tree(&tree), Some(layout));
            }
        }
    }

    #[test]
    fn only_the_panes_of_a_group_stand_below_tabs() {
        let group = DockLayout::Tabs {
            children: vec![
                DockLayout::Pane(PaneKind::Inspector),
                DockLayout::Pane(PaneKind::Source),
            ],
            active: 0,
        };
        let layout = DockLayout::Split {
            dir: SplitDir::Horizontal,
            children: vec![(DockLayout::Pane(PaneKind::Graph), 3.0), (group, 2.0)],
        };
        let tree = tree_from_layout(Id::unique("test"), &layout);
        let found: Vec<Option<DockLayout>> = below_tabs(&tree)
            .into_iter()
            .map(|tile| read(&tree.tiles, tile))
            .collect();
        let expected = [PaneKind::Inspector, PaneKind::Source].map(DockLayout::Pane);
        assert_eq!(found, expected.map(Some));
    }

    /// Of Design the graph is in front, of every other area its first pane.
    #[test]
    fn tabs_hold_every_pane_of_the_area() {
        for (area, front) in [
            (Area::Design, PaneKind::Graph),
            (Area::Train, PaneKind::RecipeForm),
            (Area::Compare, PaneKind::RunTable),
        ] {
            let layout = DockLayout::default_for(area, Arrangement::Expert);
            let DockLayout::Tabs { children, active } = as_tabs(&layout) else {
                panic!("not tabs");
            };
            assert_eq!(children.len(), layout.panes().len());
            assert_eq!(children[active], DockLayout::Pane(front));
        }
    }

    /// The pane in front of each group of `tree`.
    fn in_front(tree: &Tree<PaneKind>) -> Vec<PaneKind> {
        tree.tiles
            .tiles()
            .filter_map(|tile| match tile {
                Tile::Container(Container::Tabs(tabs)) => tabs.active,
                _ => None,
            })
            .filter_map(|tab| match tree.tiles.get(tab) {
                Some(Tile::Pane(kind)) => Some(*kind),
                _ => None,
            })
            .collect()
    }

    /// Another area can ask for a pane before the area of the pane was ever drawn.
    #[test]
    fn a_pane_asked_for_is_in_front_when_its_area_is_drawn_for_the_first_time() {
        let layout = as_tabs(&DockLayout::default_for(Area::Design, Arrangement::Simple));
        let mut docks = DockTrees::default();
        docks.show(PaneKind::Inspector);
        let tree = docks.tree(Area::Design, DockMode::Narrow, &layout);
        assert_eq!(in_front(tree), [PaneKind::Inspector]);

        // Fulfilled once: which tab is in front is up to the person again.
        bring_to_front(tree, PaneKind::BlockSearch);
        let tree = docks.tree(Area::Design, DockMode::Narrow, &layout);
        assert_eq!(in_front(tree), [PaneKind::BlockSearch]);
    }

    /// The inspector shares its place with the source text, also in a wide window.
    #[test]
    fn a_pane_asked_for_comes_to_the_front_of_its_group() {
        for (mode, arrangement) in [
            (DockMode::Simple, Arrangement::Simple),
            (DockMode::Expert, Arrangement::Expert),
        ] {
            let layout = DockLayout::default_for(Area::Design, arrangement);
            let mut docks = DockTrees::default();
            for pane in [PaneKind::Source, PaneKind::Inspector] {
                docks.show(pane);
                let tree = docks.tree(Area::Design, mode, &layout);
                assert_eq!(in_front(tree), [pane], "{mode:?}");
            }
        }
    }
}
