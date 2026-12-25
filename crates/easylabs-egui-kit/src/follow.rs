//! What the keyboard reaches comes into view.
//!
//! egui hands the keyboard focus on from widget to widget, but it scrolls nothing for it: with
//! Tab the focus wanders on below the edge of a pane, and nobody sees where it is. So the kit
//! looks at the end of every frame whether the focus has come to another widget, and moves
//! every scroll area around that widget as far as it takes to show all of it, and no further:
//! the list it stands in, and the pane or the dialog around the list. It is done here for every
//! widget; none of them asks for it.
//!
//! Only a focus that arrives moves anything. What is in view already stays where it is, unless it
//! stands where the content fades out at an edge; a click moves nothing under the pointer, and
//! whoever scrolls on is not pulled back. So a command that shows a widget by giving it the focus
//! asks egui to scroll there as well: the widget may have had the focus before and been scrolled
//! away since.

use crate::{fit, theme_of};
use egui::accesskit::{Action, NodeId};
use egui::emath::GuiRounding as _;
use egui::scroll_area::State;
use egui::{
    Context, Event, Id, IdMap, Rangef, Rect, ScrollArea, Ui, UiBuilder, Vec2, Vec2b, WidgetRects,
};
use std::iter::successors;

/// In how many passes, the first one included, a widget may be brought into view. The first
/// moves what is around the widget and the second finds it in view; the third is for a scroll
/// area that got too much to show only now and draws its bar a pass late. There are two passes
/// in a frame, so a change of the focus costs one more frame at most.
const PASSES: u8 = 3;

/// More uis than ever stand in each other.
const DEEPEST: usize = 1000;

/// What the kit keeps from one pass to the next, for each window.
#[derive(Debug, Clone, Copy, Default)]
struct Followed {
    /// What had the focus at the end of the last pass.
    focus: Option<Id>,
    /// What is still to come into view, and in how many more passes.
    sought: Option<(Id, u8)>,
    /// Whether the pointer was used after the last key.
    by_pointer: bool,
}

/// The key of [`Followed`] in the data of the context.
fn followed_key(ctx: &Context) -> Id {
    Id::unique(("easylabs_egui_kit.follow", ctx.viewport_id()))
}

/// What was kept at the end of the last pass.
fn followed(ctx: &Context) -> Followed {
    let key = followed_key(ctx);
    ctx.data(|data| data.get_temp(key)).unwrap_or_default()
}

/// Whether the person used the pointer last, in this pass or before it, and not the keyboard or a
/// screen reader.
pub(crate) fn by_pointer(ctx: &Context) -> bool {
    let did = ctx.input(|input| Did::read(&input.raw.events));
    did.by_pointer.unwrap_or_else(|| followed(ctx).by_pointer)
}

/// What had the keyboard focus at the end of the last pass.
pub(crate) fn last_focus(ctx: &Context) -> Option<Id> {
    followed(ctx).focus
}

/// Brings into view what the focus has come to. Runs at the end of every pass, when every
/// widget and every scroll area stands where it was drawn.
pub(crate) fn end_pass(ctx: &Context) {
    let key = followed_key(ctx);
    let mut followed = followed(ctx);
    let focus = ctx.memory(|memory| memory.focused());
    // From its own list of events egui takes out what a widget has used; the raw input keeps it.
    let did = ctx.input(|input| Did::read(&input.raw.events));
    followed.by_pointer = did.by_pointer.unwrap_or(followed.by_pointer);
    if followed.focus != focus {
        followed.focus = focus;
        followed.sought = focus.map(|id| (id, PASSES));
    } else if did.anything {
        followed.sought = None;
    }
    if let Some((id, passes)) = followed.sought {
        let done = passes <= PASSES && bring_into_view(ctx, id, followed.by_pointer);
        followed.sought = (!done && passes > 1).then(|| (id, passes - 1));
    }
    if let Some(id) = did.wants_to_see.and_then(|node| widget_of(ctx, node)) {
        // egui itself moves the innermost area for it, and draws it there in the pass after the
        // next one. Only then is it clear how far the areas around that one have to move.
        followed.sought = Some((id, PASSES + 1));
    }
    ctx.data_mut(|data| data.insert_temp(key, followed));
}

/// What a person did since the last pass, as far as it can move the focus or scroll.
#[derive(Debug, Clone, Copy, Default)]
struct Did {
    anything: bool,
    /// Whether they used the pointer, or a key or a screen reader; `None` if none of them.
    by_pointer: Option<bool>,
    /// What a screen reader wants to have in view.
    wants_to_see: Option<NodeId>,
}

impl Did {
    fn read(events: &[Event]) -> Self {
        let mut did = Self::default();
        for event in events {
            match event {
                Event::Key { pressed: true, .. } => did.by_pointer = Some(false),
                Event::PointerButton { pressed: true, .. } => did.by_pointer = Some(true),
                Event::AccessKitActionRequest(request) => {
                    did.by_pointer = Some(false);
                    if request.action == Action::ScrollIntoView {
                        did.wants_to_see = Some(request.target_node);
                    }
                }
                Event::MouseWheel { .. } => {}
                _ => continue,
            }
            did.anything = true;
        }
        did
    }
}

/// The widget that a screen reader knows as `node`.
fn widget_of(ctx: &Context, node: NodeId) -> Option<Id> {
    ctx.viewport(|viewport| {
        let mut layers = viewport.this_pass.widgets.layers();
        layers.find_map(|(_, widgets)| {
            let mut ids = widgets.iter().map(|widget| widget.id);
            ids.find(|id| id.accesskit_id() == node)
        })
    })
}

/// Moves the scroll areas around the widget `id` as far as it takes to show all of it clearly, and
/// has the frame drawn once more. Returns whether nothing is left to do for the widget: all of it
/// is in view, or it got the focus from a click on it (`by_pointer`: the pointer was used last).
fn bring_into_view(ctx: &Context, id: Id, by_pointer: bool) -> bool {
    let drawn = ctx.viewport(|viewport| viewport.this_pass.widgets.get(id).copied());
    let Some(widget) = drawn else {
        return false;
    };
    let pointer = ctx.input(|input| input.pointer.interact_pos());
    let clicked = by_pointer && pointer.is_some_and(|at| widget.interact_rect.contains(at));
    let pixels = ctx.pixels_per_point();
    if clicked {
        return true;
    }

    let areas = ctx.viewport(|viewport| {
        let pass = &viewport.this_pass;
        areas_around(&pass.widgets, &pass.used_ids, id)
    });
    let theme = theme_of(ctx);
    let fade = theme.scroll_fade();
    // The distance egui keeps to the edge too when a widget asks it to scroll there, and no less
    // than what the edge fades out.
    let gap = theme.metrics().item_gap.max(fade);
    let mut target = widget.rect;
    let mut moved = false;
    for (index, area) in areas.iter().enumerate() {
        // What is around an area moves so that the target is in view there too; around the
        // outermost one there is nothing left that could.
        let outermost = index + 1 == areas.len();
        let shown = if outermost { area.open } else { area.view };
        let way = area.way(target, shown, (gap, fade), pixels);
        if way != Vec2::ZERO {
            area.state_after(way).store(ctx, area.id);
            moved = true;
        }
        target = target.translate(way).intersect(area.view);
    }
    if moved {
        fit::settle(ctx, "what has the keyboard focus comes into view");
        return false;
    }
    let hidden = (widget.rect.size() - widget.interact_rect.size()) * pixels;
    hidden.max_elem().round() <= 0.0
}

/// The scroll areas around the widget `id` that have something to scroll, from the innermost to
/// the outermost.
///
/// egui keeps no list of them. But every scroll area notes its id for the pass, with a place of
/// no size, and [`Area::find`] tells it from everything else that has such a place.
fn areas_around(widgets: &WidgetRects, used_ids: &IdMap<Rect>, id: Id) -> Vec<Area> {
    let holders: Vec<Id> = successors(widgets.get(id), |inner| {
        let holder = widgets.get(inner.parent_id)?;
        (holder.id != inner.id).then_some(holder)
    })
    .take(DEEPEST)
    .map(|widget| widget.id)
    .collect();
    let mut found: Vec<(usize, Area)> = used_ids
        .iter()
        .filter(|(_, place)| place.min == place.max)
        .filter_map(|(area, _)| {
            let (area, content) = Area::find(widgets, *area)?;
            let depth = holders.iter().position(|holder| *holder == content)?;
            Some((depth, area))
        })
        .collect();
    found.sort_by_key(|(depth, _)| *depth);
    found.into_iter().map(|(_, area)| area).collect()
}

/// A scroll area with more in it than it shows, as it was drawn in this pass.
#[derive(Debug, Clone, Copy)]
struct Area {
    id: Id,
    /// Along which axes it scrolls.
    scrolls: Vec2b,
    /// Where it shows its content; along an axis on which it does not scroll, all of that.
    view: Rect,
    /// The part of the view that nothing around the area cuts off.
    open: Rect,
    /// Where its content stands, with what is out of view.
    content: Rect,
}

impl Area {
    /// The scroll area `id`, if it is one and has something to scroll, with the id of the ui
    /// that holds its content.
    ///
    /// The ids of its bars follow from its own id. A bar is drawn only along an axis on which
    /// not all of the content is in view, and it is as long as the view. The bars come after
    /// everything in the area, so the ui with the content is the last one before them that has
    /// the same parent; what a finger drags may stand between the two.
    fn find(widgets: &WidgetRects, id: Id) -> Option<(Self, Id)> {
        let bars = [0_usize, 1].map(|axis| widgets.get(id.with(axis)));
        let first = bars[0].or(bars[1])?;
        let (layer, place) = widgets.order(first.id)?;
        let dragged = id.with("area");
        let content = widgets
            .get_layer(layer)
            .take(place)
            .filter(|widget| widget.parent_id == first.parent_id && widget.id != dragged)
            .last()?;
        let mut area = Self {
            id,
            scrolls: Vec2b::FALSE,
            view: content.rect,
            open: content.rect,
            content: content.rect,
        };
        for (axis, bar) in bars.into_iter().enumerate() {
            let Some(bar) = bar else {
                continue;
            };
            area.scrolls[axis] = true;
            area.view.min[axis] = bar.rect.min[axis];
            area.view.max[axis] = bar.rect.max[axis];
            area.open.min[axis] = bar.interact_rect.min[axis];
            area.open.max[axis] = bar.interact_rect.max[axis];
        }
        Some((area, content.id))
    }

    /// How far the content has to move so that `target` comes into `shown`, a part of the view,
    /// with `gap` to its edge where there is room for it. It stays where it is as long as the
    /// target is clear of the last `fade` points before an edge behind which the content goes on.
    fn way(&self, target: Rect, shown: Rect, (gap, fade): (f32, f32), pixels: f32) -> Vec2 {
        let mut way = Vec2::ZERO;
        for axis in [0, 1] {
            let along = |rect: Rect| Rangef::new(rect.min[axis], rect.max[axis]);
            let seen = |way: f32| (way * pixels).round() != 0.0;
            let (target, shown) = (along(target), along(shown));
            let (view, content) = (along(self.view), along(self.content));
            let clear = Rangef::new(
                shown.min + (view.min - content.min).clamp(0.0, fade),
                shown.max - (content.max - view.max).clamp(0.0, fade),
            );
            if !self.scrolls[axis] || !seen(way_into(target, clear)) {
                continue;
            }
            // What just fits stands in the middle, with less of a gap on both sides.
            let spare = Rangef::new(0.0, shown.span() - target.span()).center();
            let wanted = way_into(target.expand(spare.min(gap).max(0.0)), shown);
            // The first line of the content never leaves the edge of the view, nor the last.
            let possible = wanted
                .max(view.max - content.max)
                .min(view.min - content.min);
            if seen(possible) {
                way[axis] = possible;
            }
        }
        way
    }

    /// The state of this area once its content has moved by `way`.
    ///
    /// egui gives out the state of a scroll area and takes it back, but lets nobody write into
    /// it. So an area of the same size is told to stand there, in a context of its own where
    /// nobody sees it, and lends its state to the real one.
    fn state_after(&self, way: Vec2) -> State {
        let offset = self.view.min - self.content.min - way;
        let content = self.content.size().round_ui();
        let builder = UiBuilder::new().max_rect(self.view.round_ui());
        let id = Id::unique("easylabs_egui_kit.follow.aside");
        let mut aside = Ui::new(Context::default(), id, builder);
        ScrollArea::new(self.scrolls)
            .auto_shrink(false)
            .min_scrolled_width(0.0)
            .min_scrolled_height(0.0)
            .scroll_offset(offset)
            .show(&mut aside, |ui| ui.allocate_space(content))
            .state
    }
}

/// How far `target` has to move to lie in `view`. If it is the longer of the two, it moves until
/// it fills the view, and shows the end from which it came.
fn way_into(target: Rangef, view: Rangef) -> f32 {
    let (start, end) = (view.min - target.min, view.max - target.max);
    if start > 0.0 && end > 0.0 {
        start.min(end)
    } else if start < 0.0 && end < 0.0 {
        start.max(end)
    } else {
        0.0
    }
}
