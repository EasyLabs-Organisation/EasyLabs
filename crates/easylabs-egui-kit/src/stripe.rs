//! The coloured stripe at the left edge of a box, which says what kind of box it is.

use egui::emath::GuiRounding as _;
use egui::{Color32, CornerRadius, Painter, Pos2, Rect, Shape, Stroke, Vec2};

/// How many steps a round corner is drawn in.
const CORNER_STEPS: u8 = 6;

/// Paints a stripe of `width` at the left edge of the box `rect` with the corners `corner`. The
/// stripe follows the corners, also where they are wider than itself: nothing of it stands out
/// of the box.
pub fn edge_stripe(
    painter: &Painter,
    rect: Rect,
    corner: CornerRadius,
    width: f32,
    color: Color32,
) {
    // Boxes are drawn on whole pixels, so the stripe has to be as well.
    let scale = painter.pixels_per_point();
    let pixel = 1.0 / scale;
    let rect = rect.round_to_pixels(scale);
    let width = width.max(pixel).round_to_pixels(scale);
    let outline = outline(rect, corner, width, pixel / 100.0);
    if outline.len() > 2 {
        painter.add(Shape::convex_polygon(outline, color, Stroke::NONE));
    }
}

/// The outline of the part of a box that is at most `width` away from its left edge, clockwise
/// from the upper end of the straight part of that edge. Two points closer than `same` are one.
fn outline(rect: Rect, corner: CornerRadius, width: f32, same: f32) -> Vec<Pos2> {
    if !rect.is_positive() || !rect.is_finite() {
        return Vec::new();
    }
    let width = width.clamp(0.0, rect.width());
    // No corner reaches over the middle of the box.
    let widest = (rect.center() - rect.min).min_elem();
    let round = |radius: u8| bend(f32::from(radius).min(widest), width);
    let above = round(corner.nw).into_iter().map(|at| rect.left_top() + at);
    let below = round(corner.sw)
        .into_iter()
        .rev()
        .map(|at| rect.left_bottom() + Vec2::new(at.x, -at.y));
    let mut points: Vec<Pos2> = above.chain(below).collect();
    points.dedup_by(|next, before| next.distance(*before) < same);
    if points.len() > 1 && points[0].distance(points[points.len() - 1]) < same {
        points.pop();
    }
    points
}

/// The way from the left edge round a corner of `radius` to where the stripe ends, measured
/// inwards from where the corner would be if it were not round.
fn bend(radius: f32, width: f32) -> Vec<Vec2> {
    // The angle at which the stripe leaves the corner; a quarter turn is the whole corner.
    let last = if radius > 0.0 {
        (1.0 - width.min(radius) / radius).acos()
    } else {
        0.0
    };
    let mut way: Vec<Vec2> = (0..=CORNER_STEPS)
        .map(|step| {
            let angle = last * f32::from(step) / f32::from(CORNER_STEPS);
            radius * Vec2::new(1.0 - angle.cos(), 1.0 - angle.sin())
        })
        .collect();
    let height = way.last().map_or(0.0, |end| end.y);
    way.push(Vec2::new(width, height));
    way
}
