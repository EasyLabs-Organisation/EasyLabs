//! What a frame shows as text, read from the shapes it painted: for tests that no text lies on
//! another one and that a label keeps clear of the frame around it.

use egui::emath::{Rot2, TSTransform};
use egui::epaint::TextShape;
use egui::{Rect, Shape, pos2};
use egui_kittest::Harness;

/// From this opacity on a rectangle lets nothing through that could be read.
const HIDES_FROM: u8 = 230;

/// A row of text of the last frame, as far as it is to be seen.
#[derive(Debug, Clone, PartialEq)]
pub struct DrawnRow {
    /// Its characters, also those its painter cut off.
    pub text: String,
    /// The box around its letters: without the spaces at its ends and without what its painter
    /// cut off.
    pub ink: Rect,
    /// The parts of `ink` that nothing hides.
    pub seen: Vec<Rect>,
    /// Which of the painted texts the row belongs to.
    text_number: usize,
}

/// The rows of text in the last frame of `harness`, in the order they were painted; a row
/// nothing is to be seen of is left out.
///
/// A rectangle that lets nothing through hides the rows painted before it where `hides` says so
/// of the rectangle: the frame of a window hides what lies below the window, while a badge that
/// came to lie on a name leaves the name in [`DrawnRow::seen`], so that a test finds both at
/// the same place.
pub fn drawn_rows<S>(harness: &Harness<'_, S>, hides: impl Fn(Rect) -> bool) -> Vec<DrawnRow> {
    let mut drawn = Drawn {
        rows: Vec::new(),
        texts: 0,
        hides,
    };
    for clipped in &harness.output().shapes {
        drawn.add(
            &clipped.shape,
            clipped.clip_rect,
            clipped.transform_after_tessellation,
        );
    }
    drawn.rows.retain(|row| !row.seen.is_empty());
    drawn.rows
}

/// The pairs among `rows` of which letters are to be seen at the same place, each with that
/// place; the first of a pair was painted first. The rows of one text are not compared with
/// each other, and a row that was painted twice at one place looks like one. Two rows may
/// reach into each other by `slack`, because the edges of letters are soft.
pub fn rows_on_each_other(rows: &[DrawnRow], slack: f32) -> Vec<(&DrawnRow, &DrawnRow, Rect)> {
    let mut downwards: Vec<usize> = (0..rows.len()).collect();
    downwards.sort_by(|a, b| rows[*a].ink.top().total_cmp(&rows[*b].ink.top()));
    let mut found = Vec::new();
    for (at, &upper) in downwards.iter().enumerate() {
        for &lower in &downwards[at + 1..] {
            if rows[lower].ink.top() + slack >= rows[upper].ink.bottom() {
                // This one and all that follow begin where the upper row ends, or below it.
                break;
            }
            let first = &rows[upper.min(lower)];
            let second = &rows[upper.max(lower)];
            if let Some(place) = first.meets(second, slack) {
                found.push((first, second, place));
            }
        }
    }
    found
}

impl DrawnRow {
    /// Where letters of both rows are to be seen at the same place.
    fn meets(&self, other: &Self, slack: f32) -> Option<Rect> {
        let twice = self.text == other.text && self.ink.expand(slack).contains_rect(other.ink);
        if self.text_number == other.text_number || twice {
            return None;
        }
        self.seen
            .iter()
            .flat_map(|part| other.seen.iter().map(|seen| part.intersect(*seen)))
            .find(|both| both.width() > slack && both.height() > slack)
    }
}

/// The rows found so far.
struct Drawn<H> {
    rows: Vec<DrawnRow>,
    /// How many texts were painted so far.
    texts: usize,
    hides: H,
}

impl<H: Fn(Rect) -> bool> Drawn<H> {
    /// Adds what `shape` paints within `clip`, moved to its place by `to_place`.
    fn add(&mut self, shape: &Shape, clip: Rect, to_place: TSTransform) {
        match shape {
            Shape::Vec(shapes) => {
                for shape in shapes {
                    self.add(shape, clip, to_place);
                }
            }
            Shape::Text(text) => self.add_text(text, clip, to_place),
            // A picture is a rectangle too; which parts of it are opaque only the picture
            // knows.
            Shape::Rect(rect) if rect.fill.a() >= HIDES_FROM && rect.brush.is_none() => {
                let place = to_place * rect.rect;
                if (self.hides)(place) {
                    self.hide(place.intersect(clip));
                }
            }
            _ => {}
        }
    }

    fn add_text(&mut self, text: &TextShape, clip: Rect, to_place: TSTransform) {
        self.texts += 1;
        if text.opacity_factor <= 0.0 {
            return;
        }
        let turned = Rot2::from_angle(text.angle);
        for row in &text.galley.rows {
            let visuals = &row.visuals;
            let mut letters = Rect::NOTHING;
            for vertex in &visuals.mesh.vertices[visuals.glyph_vertex_range.clone()] {
                letters.extend_with(vertex.pos);
            }
            if !letters.is_finite() {
                // Only spaces, or nothing at all.
                continue;
            }
            let on_page = letters
                .translate(row.pos.to_vec2())
                .rotate_bb(turned)
                .translate(text.pos.to_vec2());
            let ink = (to_place * on_page).intersect(clip);
            if ink.is_positive() {
                self.rows.push(DrawnRow {
                    text: row.glyphs.iter().map(|glyph| glyph.chr).collect(),
                    ink,
                    seen: vec![ink],
                    text_number: self.texts,
                });
            }
        }
    }

    /// Takes `place` out of what is to be seen of every row so far.
    fn hide(&mut self, place: Rect) {
        for row in &mut self.rows {
            if row.ink.intersect(place).is_positive() {
                row.seen = row
                    .seen
                    .iter()
                    .flat_map(|part| without(*part, place))
                    .collect();
            }
        }
    }
}

/// What is left of `part` without `hole`: above it, below it and at its two sides.
fn without(part: Rect, hole: Rect) -> Vec<Rect> {
    let hole = part.intersect(hole);
    if !hole.is_positive() {
        return vec![part];
    }
    [
        Rect::from_min_max(part.min, pos2(part.right(), hole.top())),
        Rect::from_min_max(pos2(part.left(), hole.bottom()), part.max),
        Rect::from_min_max(pos2(part.left(), hole.top()), hole.left_bottom()),
        Rect::from_min_max(hole.right_top(), pos2(part.right(), hole.bottom())),
    ]
    .into_iter()
    .filter(Rect::is_positive)
    .collect()
}
