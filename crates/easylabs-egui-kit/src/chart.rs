//! The frame of a chart, the same in every area: a quiet inset field, a title for each
//! axis that names what it measures and in which unit, round values along both axes, and the
//! room for all of them measured from the text, never guessed. Only the values going up have a
//! thin line across the plot, those across a short mark at its foot, so that the grid stays
//! behind the curves.
//!
//! An area draws its own series inside [`ChartFrame::plot`]; the frame only places the
//! axes. Every length and colour comes from the [`KitTheme`](crate::KitTheme) in force.

use crate::theme::proportions::{
    CHART_HEIGHT_LINES, CHART_MIN_HEIGHT_LINES, CHART_MIN_WIDTH_LINES, CHART_NUMBERS_APART,
};
use crate::{Sign, theme};
use easylabs_theme::Role;
use egui::{Align2, FontId, Painter, Pos2, Rect, Sense, Stroke, TextStyle, Ui, Vec2};
use std::cell::Cell;

/// The texts around a chart.
#[derive(Debug, Clone, Copy)]
pub struct AxisTitles<'a> {
    /// What runs across, with its unit, such as "Step".
    pub across: &'a str,
    /// What runs up, with its unit, such as "Loss".
    pub up: &'a str,
}

/// A chart laid out in `ui`: the whole field, the inner area of the plot, and the painter
/// clipped to the field.
pub struct ChartFrame {
    /// The whole field of the chart, axes and titles included.
    pub outer: Rect,
    /// The area inside the axes, where the series go.
    pub plot: Rect,
    /// Paints inside [`Self::outer`].
    pub painter: Painter,
    font: FontId,
    muted: egui::Color32,
    grid: Stroke,
    gap: f32,
    /// How far a mark along the axis across reaches below the plot.
    mark: f32,
    /// Where the last label along the axis across ends.
    across_end: Cell<f32>,
}

/// Where the scrolling content of the pane being drawn starts, and how tall its view is.
#[derive(Debug, Clone, Copy)]
struct View {
    top: f32,
    height: f32,
}

/// The key under which [`view_start`] keeps the [`View`] of the pane being drawn.
fn view_key() -> egui::Id {
    egui::Id::unique("easylabs_egui_kit.chart_view")
}

/// Marks the top of the scrolling content of a pane that holds a chart; call it first
/// inside the scroll area. [`chart_size`] then fits the chart into the part of the view
/// left below it, the same however far the pane is scrolled.
pub fn view_start(ui: &Ui) {
    let view = View {
        top: ui.cursor().top(),
        height: ui.clip_rect().height(),
    };
    ui.data_mut(|data| data.insert_temp(view_key(), view));
}

/// The size a chart takes in `ui`: the width of the room (but never less than a few lines
/// of text), and as tall as the view of the pane leaves below the chart's place, less
/// `below_lines` lines of body text for what follows it, between
/// [`CHART_MIN_HEIGHT_LINES`] and [`CHART_HEIGHT_LINES`] lines of body text. In a pane too
/// short for that the chart keeps its least height and the pane scrolls; without
/// [`view_start`] it takes its greatest height.
pub fn chart_size(ui: &Ui, below_lines: f32) -> Vec2 {
    let line = ui.text_style_height(&TextStyle::Body);
    let most = line * CHART_HEIGHT_LINES;
    let height = ui
        .data(|data| data.get_temp::<View>(view_key()))
        .map_or(most, |view| {
            view.height - (ui.cursor().top() - view.top) - line * below_lines
        });
    Vec2::new(
        ui.available_width().max(line * CHART_MIN_WIDTH_LINES),
        height.clamp(line * CHART_MIN_HEIGHT_LINES, most),
    )
}

/// Takes room for a chart of `size` and draws its field and the titles of its axes.
/// `widest_value` is the longest label the axis going up will show, so that the room left
/// of the plot fits it.
pub fn chart_frame(
    ui: &mut Ui,
    size: Vec2,
    titles: AxisTitles<'_>,
    widest_value: &str,
) -> ChartFrame {
    let kit = theme(ui);
    let metrics = *kit.metrics();
    let (outer, _) = ui.allocate_exact_size(size, Sense::hover());
    let painter = ui.painter_at(outer);
    let font = FontId::proportional(kit.fonts().small);
    let muted = kit.color(Role::TextMuted);
    painter.rect_filled(
        outer,
        kit.corner(metrics.radius_m),
        kit.color(Role::InsetBg),
    );
    let line = ui.ctx().fonts_mut(|fonts| fonts.row_height(&font));
    let value_width = ui
        .fonts_mut(|fonts| fonts.layout_no_wrap(widest_value.to_owned(), font.clone(), muted))
        .size()
        .x;
    let gap = metrics.gap_s;
    let plot = Rect::from_min_max(
        outer.min + Vec2::new(gap + value_width + gap, gap + line + gap),
        outer.max - Vec2::new(metrics.gap_m, gap + line + gap + line + gap),
    );
    // The title of the axis going up stands above it, the one across below the values.
    painter.text(
        Pos2::new(outer.left() + gap, outer.top() + gap),
        Align2::LEFT_TOP,
        titles.up,
        font.clone(),
        muted,
    );
    painter.text(
        Pos2::new(plot.center().x, outer.bottom() - gap),
        Align2::CENTER_BOTTOM,
        titles.across,
        font.clone(),
        muted,
    );
    let grid = Stroke::new(metrics.hairline, kit.color(Role::Border));
    painter.line_segment([plot.left_bottom(), plot.right_bottom()], grid);
    ChartFrame {
        outer,
        plot,
        painter,
        font,
        muted,
        grid,
        gap,
        mark: metrics.gap_xs,
        across_end: Cell::new(f32::NEG_INFINITY),
    }
}

impl ChartFrame {
    /// A value on the axis going up: a grid line across the plot at `y`, `label` left of it.
    pub fn value_mark(&self, y: f32, label: &str) {
        if !(self.plot.top()..=self.plot.bottom()).contains(&y) {
            return;
        }
        self.painter.hline(self.plot.x_range(), y, self.grid);
        self.painter.text(
            Pos2::new(self.plot.left() - self.gap, y),
            Align2::RIGHT_CENTER,
            label,
            self.font.clone(),
            self.muted,
        );
    }

    /// A value on the axis across: a short mark below the plot at `x`, `label` under it. The marks
    /// come from left to right. At the edge of the field the label moves inwards, so that a long
    /// number stays whole; where it would come too close to the label before it, it is left out.
    pub fn across_mark(&self, x: f32, label: &str) {
        if !(self.plot.left()..=self.plot.right()).contains(&x) {
            return;
        }
        let foot = self.plot.bottom();
        self.painter.vline(x, foot..=foot + self.mark, self.grid);
        let label = self
            .painter
            .layout_no_wrap(label.to_owned(), self.font.clone(), self.muted);
        let below = Pos2::new(x, self.plot.bottom() + self.gap);
        let place = Align2::CENTER_TOP.anchor_size(below, label.size());
        let room = self.outer.x_range().shrink(self.gap);
        let left = place.left().min(room.max - place.width()).max(room.min);
        if left < self.across_end.get() + CHART_NUMBERS_APART * self.font.size {
            return;
        }
        self.across_end.set(left + place.width());
        let at = Pos2::new(left, place.top());
        self.painter.galley(at, label, self.muted);
    }

    /// `text` in the middle of the plot, for a chart with nothing to draw.
    pub fn note(&self, text: &str) {
        self.painter.text(
            self.plot.center(),
            Align2::CENTER_CENTER,
            text,
            self.font.clone(),
            self.muted,
        );
    }

    /// `text` at the top left inside the plot with `sign` before it, both in the colour of
    /// the sign, for a mark such as "smoothed": its form says the same as its colour.
    pub fn tag(&self, ui: &Ui, sign: Sign, text: &str) {
        let kit = theme(ui);
        let color = kit.color(sign.role());
        let line = ui.fonts_mut(|fonts| fonts.row_height(&self.font));
        let place = Rect::from_min_size(
            self.plot.left_top() + Vec2::splat(self.gap),
            Vec2::splat(line),
        );
        let width = crate::theme::sign_shapes::line_width(place, kit.metrics().stroke);
        self.painter
            .extend(sign.shapes(place, Stroke::new(width, color)));
        self.painter.text(
            place.right_top() + Vec2::new(kit.metrics().gap_xs, 0.0),
            Align2::LEFT_TOP,
            text,
            self.font.clone(),
            color,
        );
    }
}

/// How far the ends of [`round_range`] go past their round values, as a part of the distance
/// between two of those.
const PAST: f64 = 1e-6;
/// Two numbers this close, measured the same way, are one and the same, a last digit apart.
const SAME: f64 = 1e-9;

/// How far apart round values from `low` to `high` can be, the closest first: 1, 2 or 5 times a
/// power of ten. With the first distance the range has about `count` of them; going past them by
/// [`PAST`] makes it no wider.
fn round_gaps(low: f64, high: f64, count: usize) -> impl Iterator<Item = f64> {
    let raw = (high - low) / count.max(1) as f64;
    let power = 10_f64.powf(raw.log10().floor());
    [1, 2, 5, 10, 20, 50, 100]
        .into_iter()
        .map(move |factor| f64::from(factor) * power)
        .filter(move |gap| *gap >= raw * (1.0 - PAST - PAST))
}

/// Round values from `low` to `high`, about `count` of them, 1, 2 or 5 times a power of ten
/// apart and at least `smallest` apart. Empty if the range is empty or not finite.
pub fn round_ticks(low: f64, high: f64, count: usize, smallest: f64) -> Vec<f64> {
    if !(low.is_finite() && high.is_finite() && high > low) {
        return Vec::new();
    }
    let Some(gap) = round_gaps(low, high, count).next() else {
        return Vec::new();
    };
    let gap = gap.max(smallest);
    let first = (low / gap).ceil();
    let last = (high / gap).floor();
    if !(first.is_finite() && last.is_finite()) || last - first > 100.0 {
        return Vec::new();
    }
    let mut ticks = Vec::new();
    let mut index = first;
    while index <= last {
        ticks.push(index * gap);
        // Two values that differ in their last digit only, as a smoothed curve that stays the
        // same has, are so many gaps from zero that one more is no other number any longer.
        let next = index + 1.0;
        if next <= index {
            break;
        }
        index = next;
    }
    ticks
}

/// `low` and `high` moved outwards to the round values of an axis with about `count` numbers
/// ([`round_ticks`]), so that a number stands at both of its ends. They go past those values by so
/// little that nobody sees it: an error in the last digit would leave out their numbers.
pub fn round_range(low: f64, high: f64, count: usize) -> (f64, f64) {
    if !(low.is_finite() && high.is_finite() && high > low) {
        return (low, high);
    }
    let widened = |gap: f64| {
        let (lowest, highest) = ((low / gap + SAME).floor(), (high / gap - SAME).ceil());
        // 0 is exact, and an axis that begins there does not go below it.
        let lowest = if lowest == 0.0 { 0.0 } else { lowest - PAST };
        ((lowest * gap).min(low), ((highest + PAST) * gap).max(high))
    };
    // Its round values are further apart in the wider range, or closer to each other. Both of its
    // ends have to be among them.
    round_gaps(low, high, count)
        .find_map(|gap| {
            let (low, high) = widened(gap);
            let own = round_gaps(low, high, count).next()?;
            let parts = gap / own;
            ((parts - parts.round()).abs() < SAME).then_some((low, high))
        })
        .unwrap_or((low, high))
}

/// How many digits after the separator the labels of round values `gap` apart need, so
/// that neighbours never read the same.
pub fn decimals_for(gap: f64) -> u8 {
    if !(gap.is_finite() && gap > 0.0) {
        return 0;
    }
    let needed = -gap.log10().floor();
    if needed <= 0.0 {
        0
    } else {
        needed.min(f64::from(u8::MAX)) as u8
    }
}
