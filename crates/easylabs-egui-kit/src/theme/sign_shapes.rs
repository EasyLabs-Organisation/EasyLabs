//! The outlines of the signs ([`Sign`](crate::Sign)): each one a different form, so that a
//! sign says what it means also to someone who cannot tell its colour apart. They are
//! drawn, not written, so that they look the same in every font.

use crate::Sign;
use egui::{Pos2, Rect, Shape, Stroke, pos2};

/// The point at `(x, y)` of `rect`, where both run from 0 to 1.
fn at(rect: Rect, x: f32, y: f32) -> Pos2 {
    pos2(
        rect.min.x + x * rect.width(),
        rect.min.y + y * rect.height(),
    )
}

/// The width of the lines of a sign in `rect`: never thinner than `stroke`, and a tenth of
/// the sign, so that it grows with the text.
pub(crate) fn line_width(rect: Rect, stroke: f32) -> f32 {
    stroke.max(rect.height() / 10.0)
}

/// The shapes of `sign` in `rect`, drawn with `stroke`.
pub(crate) fn shapes(sign: Sign, rect: Rect, stroke: Stroke) -> Vec<Shape> {
    let line = |points: &[(f32, f32)]| {
        Shape::line(
            points.iter().map(|&(x, y)| at(rect, x, y)).collect(),
            stroke,
        )
    };
    let dot =
        |x: f32, y: f32| Shape::circle_filled(at(rect, x, y), stroke.width * 0.75, stroke.color);
    let ring = || Shape::circle_stroke(at(rect, 0.5, 0.5), rect.height() * 0.42, stroke);
    match sign {
        // A tick.
        Sign::Done => vec![line(&[(0.18, 0.55), (0.42, 0.78), (0.84, 0.28)])],
        // A triangle with an exclamation mark.
        Sign::Attention => vec![
            Shape::closed_line(
                vec![
                    at(rect, 0.5, 0.08),
                    at(rect, 0.94, 0.88),
                    at(rect, 0.06, 0.88),
                ],
                stroke,
            ),
            line(&[(0.5, 0.36), (0.5, 0.6)]),
            dot(0.5, 0.74),
        ],
        // A ring with a cross.
        Sign::Problem => vec![
            ring(),
            line(&[(0.34, 0.34), (0.66, 0.66)]),
            line(&[(0.66, 0.34), (0.34, 0.66)]),
        ],
        // A ring with an "i".
        Sign::Hint => vec![ring(), dot(0.5, 0.3), line(&[(0.5, 0.45), (0.5, 0.72)])],
    }
}
