//! Small signs that carry meaning next to a text, so that it does not hang on colour alone.
//!
//! Each [`Sign`] has its own colour and its own form: a tick, a triangle, a ring with a
//! cross, a ring with an "i". [`status_line`] puts a sign before a text in the same colour;
//! every place that shows a state in the colour of success, warning or danger uses it.

use crate::display::one_line;
use crate::{KitTheme, theme};
use easylabs_theme::Role;
use egui::{
    Align, Label, Layout, Rect, Response, RichText, Sense, Shape, Stroke, TextStyle, Ui, Vec2, vec2,
};

/// What a sign says.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Sign {
    /// Done or met: a tick.
    Done,
    /// Needs attention: a triangle with an exclamation mark.
    Attention,
    /// Failed or refused: a ring with a cross.
    Problem,
    /// A hint: a ring with an "i".
    Hint,
}

impl Sign {
    /// Every sign.
    pub const ALL: [Sign; 4] = [Self::Done, Self::Attention, Self::Problem, Self::Hint];

    /// The colour role of the sign and of the text beside it.
    pub const fn role(self) -> Role {
        match self {
            Self::Done => Role::Success,
            Self::Attention => Role::Warning,
            Self::Problem => Role::Danger,
            Self::Hint => Role::Info,
        }
    }

    /// The shapes of the sign in `rect`, drawn with `stroke`.
    pub fn shapes(self, rect: Rect, stroke: Stroke) -> Vec<Shape> {
        crate::theme::sign_shapes::shapes(self, rect, stroke)
    }
}

/// Paints `sign` in the colour of `role`, in a square one line of body text high. It is a
/// picture: assistive technology reads the text next to it instead.
pub(crate) fn paint_sign(ui: &mut Ui, theme: &KitTheme, role: Role, kind: Sign) {
    paint_sign_before(ui, theme, role, kind, &TextStyle::Body);
}

/// The same before a text in `style`, also one that is higher than body text: the sign stands
/// beside the middle of its first line.
pub(crate) fn paint_sign_before(
    ui: &mut Ui,
    theme: &KitTheme,
    role: Role,
    kind: Sign,
    style: &TextStyle,
) {
    let side = ui.text_style_height(&TextStyle::Body);
    let line = ui.text_style_height(style).max(side);
    let (room, _) = ui.allocate_exact_size(vec2(side, line), Sense::hover());
    let rect = Rect::from_center_size(room.center(), Vec2::splat(side));
    let width = crate::theme::sign_shapes::line_width(rect, theme.metrics().stroke);
    let stroke = Stroke::new(width, theme.color(role));
    ui.painter().extend(kind.shapes(rect, stroke));
}

/// Paints `sign` in its colour, one line of body text high.
pub fn sign(ui: &mut Ui, sign: Sign) {
    let theme = theme(ui);
    paint_sign(ui, &theme, sign.role(), sign);
}

/// `sign`, then `text` in the colour of the sign, wrapped, as one safe line
/// ([`one_line`]). The text is what assistive technology reads; the sign says the same to
/// the eye in a form, not only in a colour.
pub fn status_line(ui: &mut Ui, sign: Sign, text: &str) -> Response {
    let theme = theme(ui);
    ui.with_layout(Layout::left_to_right(Align::Min), |ui| {
        paint_sign(ui, &theme, sign.role(), sign);
        ui.add(Label::new(RichText::new(one_line(text)).color(theme.color(sign.role()))).wrap())
    })
    .inner
}
