//! How the curves of the chosen runs are told apart: by colour, and also by the pattern of
//! the line and the shape of its marks, so that no one depends on seeing colours.

use egui::epaint::{CircleShape, PathShape, RectShape};
use egui::{Color32, CornerRadius, Painter, Pos2, Rect, Shape, Stroke, StrokeKind, vec2};

/// The pattern of a line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dash {
    /// Drawn through.
    Solid,
    /// Long dashes.
    Dashed,
    /// Dots.
    Dotted,
    /// Long and short dashes in turn.
    Alternating,
}

/// The shape of the marks on a line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mark {
    /// A circle.
    Circle,
    /// A square.
    Square,
    /// A triangle.
    Triangle,
    /// A diamond.
    Diamond,
}

const DASHES: [Dash; 4] = [Dash::Solid, Dash::Dashed, Dash::Dotted, Dash::Alternating];
const MARKS: [Mark; 4] = [Mark::Circle, Mark::Square, Mark::Triangle, Mark::Diamond];

/// How one curve is drawn.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SeriesStyle {
    /// The colour.
    pub color: Color32,
    /// The pattern of the line.
    pub dash: Dash,
    /// The shape of its marks.
    pub mark: Mark,
}

/// Which colour, line pattern and mark a curve has, each by its place among all there are. The
/// colours are those of the theme, whose first ones are also the easiest to tell apart for eyes
/// that see colours weakly.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SeriesLook {
    /// The place of the colour; after the last one they begin again.
    pub color: usize,
    /// The place of the line pattern, below [`SeriesLook::DASHES`].
    pub dash: usize,
    /// The place of the mark, below [`SeriesLook::MARKS`].
    pub mark: usize,
}

impl SeriesLook {
    /// How many line patterns there are.
    pub const DASHES: usize = DASHES.len();
    /// How many marks there are.
    pub const MARKS: usize = MARKS.len();

    /// The look of the curve at `index` where every curve has a colour of its own: the colours
    /// in turn, and pattern and mark so that the first sixteen curves differ in their shape alone.
    pub fn at(index: usize) -> Self {
        Self {
            color: index,
            dash: index % Self::DASHES,
            mark: (index / Self::DASHES) % Self::MARKS,
        }
    }

    /// The style of this look with the `colors` of the theme.
    pub fn style(self, colors: &[Color32]) -> SeriesStyle {
        let color = if colors.is_empty() {
            Color32::GRAY
        } else {
            colors[self.color % colors.len()]
        };
        SeriesStyle {
            color,
            dash: DASHES[self.dash % Self::DASHES],
            mark: MARKS[self.mark % Self::MARKS],
        }
    }
}

impl Dash {
    /// The key of its name in the texts.
    pub fn key(self) -> &'static str {
        match self {
            Self::Solid => "compare.style.solid",
            Self::Dashed => "compare.style.dashed",
            Self::Dotted => "compare.style.dotted",
            Self::Alternating => "compare.style.dash_dot",
        }
    }
}

impl Mark {
    /// The key of its name in the texts.
    pub fn key(self) -> &'static str {
        match self {
            Self::Circle => "compare.style.circle",
            Self::Square => "compare.style.square",
            Self::Triangle => "compare.style.triangle",
            Self::Diamond => "compare.style.diamond",
        }
    }
}

/// Draws the line through `points` in `style`, `width` points wide.
pub fn line(painter: &Painter, points: &[Pos2], style: &SeriesStyle, width: f32) {
    if points.len() < 2 {
        return;
    }
    let stroke = Stroke::new(width, style.color);
    let unit = width.max(1.0);
    match style.dash {
        Dash::Solid => {
            painter.add(Shape::Path(PathShape::line(points.to_vec(), stroke)));
        }
        Dash::Dashed => {
            painter.extend(Shape::dashed_line(points, stroke, 6.0 * unit, 4.0 * unit));
        }
        Dash::Dotted => {
            painter.extend(Shape::dotted_line(
                points,
                style.color,
                3.0 * unit,
                0.8 * unit,
            ));
        }
        Dash::Alternating => {
            painter.extend(Shape::dashed_line_with_offset(
                points,
                stroke,
                &[7.0 * unit, 1.5 * unit],
                &[3.0 * unit, 3.0 * unit],
                0.0,
            ));
        }
    }
}

/// Draws one mark of `style` at `center`, `size` points across.
pub fn mark(painter: &Painter, center: Pos2, style: &SeriesStyle, size: f32) {
    let half = size / 2.0;
    let fill = style.color;
    match style.mark {
        Mark::Circle => {
            painter.add(CircleShape::filled(center, half, fill));
        }
        Mark::Square => {
            let rect = Rect::from_center_size(center, vec2(size, size) * 0.9);
            painter.add(RectShape::filled(rect, CornerRadius::ZERO, fill));
        }
        Mark::Triangle => {
            let points = vec![
                center + vec2(0.0, -half),
                center + vec2(half, half),
                center + vec2(-half, half),
            ];
            painter.add(PathShape::convex_polygon(points, fill, Stroke::NONE));
        }
        Mark::Diamond => {
            let points = vec![
                center + vec2(0.0, -half),
                center + vec2(half, 0.0),
                center + vec2(0.0, half),
                center + vec2(-half, 0.0),
            ];
            painter.add(PathShape::convex_polygon(points, fill, Stroke::NONE));
        }
    }
}

/// Draws the sample of `style` for a legend in `rect`: a piece of line with a mark in its
/// middle.
pub fn sample(painter: &Painter, rect: Rect, style: &SeriesStyle, width: f32) {
    let y = rect.center().y;
    line(
        painter,
        &[Pos2::new(rect.left(), y), Pos2::new(rect.right(), y)],
        style,
        width,
    );
    mark(painter, rect.center(), style, width * 3.5);
}

/// Draws the frame of a mark for a value that is not finite: an empty shape with a stroke,
/// so that it never looks like a point of the line.
pub fn hollow_mark(painter: &Painter, center: Pos2, style: &SeriesStyle, size: f32) {
    let rect = Rect::from_center_size(center, vec2(size, size));
    painter.add(RectShape::stroke(
        rect,
        CornerRadius::ZERO,
        Stroke::new(1.5, style.color),
        StrokeKind::Middle,
    ));
    painter.line_segment(
        [rect.left_top(), rect.right_bottom()],
        Stroke::new(1.5, style.color),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_sixteen_curves_differ_in_shape_alone() {
        let colors = [Color32::RED];
        let mut seen = std::collections::BTreeSet::new();
        for index in 0..16 {
            let style = SeriesLook::at(index).style(&colors);
            assert!(seen.insert((style.dash as u8, style.mark as u8)));
        }
    }

    #[test]
    fn the_colours_of_the_theme_are_used_in_turn() {
        let colors = [Color32::RED, Color32::GREEN];
        let color = |index: usize, colors: &[Color32]| SeriesLook::at(index).style(colors).color;
        assert_eq!(color(0, &colors), Color32::RED);
        assert_eq!(color(1, &colors), Color32::GREEN);
        assert_eq!(color(2, &colors), Color32::RED);
        assert_eq!(color(0, &[]), Color32::GRAY);
    }
}
