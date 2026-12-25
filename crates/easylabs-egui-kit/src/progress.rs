//! A row of progress: what is running, how far, and a way to stop it.

use crate::{KitTheme, edge_stripe, texts, theme};
use easylabs_theme::Role;
use egui::{
    Align, Color32, CornerRadius, Label, Layout, Painter, Rect, Response, Sense, Stroke,
    StrokeKind, Ui, WidgetInfo, accesskit, pos2, vec2,
};

/// Shows `label`, a progress bar and, if `cancellable`, a cancel button; returns whether
/// the cancel button was pressed (by pointer or keyboard).
///
/// `progress` runs from 0 to 1 and is held at the ends; `None` (or not a number) means the
/// amount is unknown: the bar then shows slanted stripes in the accent colour and does not
/// move, so a waiting interface asks for no frames. The whole length of the bar is a quiet
/// fill, in high contrast an edge. For assistive technology the bar is a progress indicator
/// named `label` with the percentage as its value.
pub fn progress_row(ui: &mut Ui, label: &str, progress: Option<f32>, cancellable: bool) -> bool {
    let theme = theme(ui);
    let label = &*crate::display::one_line(label);
    let mut cancelled = false;
    ui.vertical(|ui| {
        ui.add(Label::new(label).wrap());
        // One control high: a right-to-left layout would otherwise take all the height.
        let row = vec2(ui.available_width(), theme.metrics().min_interactive);
        ui.allocate_ui_with_layout(row, Layout::right_to_left(Align::Center), |ui| {
            if cancellable {
                cancelled = ui.button(texts(ui.ctx()).cancel.as_str()).clicked();
            }
            let width = ui.available_width();
            bar(ui, &theme, label, progress, width);
        });
    });
    cancelled
}

/// The bar of [`progress_row`] alone, `width` wide, for a line that says in words what is
/// running. For assistive technology it is a progress indicator named `label`.
pub fn progress_bar(ui: &mut Ui, label: &str, progress: Option<f32>, width: f32) -> Response {
    let theme = theme(ui);
    let label = &*crate::display::one_line(label);
    bar(ui, &theme, label, progress, width)
}

/// Paints the filled part of the track `rect` with the corners `corner`: from its left end as
/// far as `fraction` of its width, from 0 to 1. However short that part is, it stays inside of
/// the round end of the track.
pub fn track_fill(
    painter: &Painter,
    rect: Rect,
    corner: CornerRadius,
    fraction: f32,
    color: Color32,
) {
    let mut filled = rect;
    filled.set_width(rect.width() * fraction.clamp(0.0, 1.0));
    if filled.width() >= rect.height() {
        painter.rect_filled(filled, corner, color);
    } else if filled.is_positive() {
        // A box this short cannot have corners as round as those of the track.
        edge_stripe(painter, rect, corner, filled.width(), color);
    }
}

/// The bar itself.
fn bar(ui: &mut Ui, theme: &KitTheme, label: &str, progress: Option<f32>, width: f32) -> Response {
    let progress = progress
        .filter(|value| !value.is_nan())
        .map(|value| value.clamp(0.0, 1.0));
    let metrics = theme.metrics();
    let size = vec2(width, metrics.progress_height);
    let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
    response.widget_info(|| {
        let mut info =
            WidgetInfo::labeled(accesskit::Role::ProgressIndicator, ui.is_enabled(), label);
        // The value of a progress indicator is a percentage.
        info.value = progress.map(|fraction| (f64::from(fraction) * 100.0).round());
        info
    });
    if ui.is_rect_visible(rect) {
        let corner = theme.corner(metrics.radius_s);
        let ground = if theme.outlines() {
            Role::InsetBg
        } else {
            Role::HoverBg
        };
        let painter = ui.painter();
        painter.rect_filled(rect, corner, theme.color(ground));
        match progress {
            Some(fraction) => {
                track_fill(painter, rect, corner, fraction, theme.color(Role::Accent));
            }
            None => {
                // Slanted stripes in the accent colour: they stand out from the ground of the
                // bar, and do not look like an amount that is done. They stay between its
                // round ends, and what is left over is the same on both sides.
                let stripes = painter.with_clip_rect(rect.intersect(painter.clip_rect()));
                let stroke = Stroke::new(metrics.strong_stroke, theme.color(Role::Accent));
                let round = (rect.center() - rect.min).min_elem().min(metrics.radius_s);
                let straight = rect.x_range().shrink(round + stroke.width);
                let last = straight.max - rect.height();
                let step = rect.height() + metrics.gap_s;
                let left_over = (last - straight.min).max(0.0) % step;
                let mut x = straight.min + f32::midpoint(0.0, left_over);
                while x < last + metrics.hairline {
                    stripes.line_segment(
                        [pos2(x, rect.bottom()), pos2(x + rect.height(), rect.top())],
                        stroke,
                    );
                    x += step;
                }
            }
        }
        if theme.outlines() {
            painter.rect_stroke(
                rect,
                corner,
                Stroke::new(metrics.hairline, theme.color(Role::BorderStrong)),
                StrokeKind::Inside,
            );
        }
    }
    response
}
