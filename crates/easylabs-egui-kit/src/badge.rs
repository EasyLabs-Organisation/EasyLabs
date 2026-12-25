//! A small filled pill with a word in it.

use crate::display::one_line;
use crate::theme::proportions::CHIP_PAD_SHARE;
use crate::{KitTheme, theme};
use easylabs_theme::Role;
use egui::accesskit::Role as A11yRole;
use egui::{
    Color32, Galley, Rect, Response, RichText, Sense, Stroke, StrokeKind, TextStyle, TextWrapMode,
    Ui, Vec2, WidgetInfo, WidgetText,
};
use std::sync::Arc;

/// A pill that is laid out, but not drawn yet.
#[derive(Debug, Clone)]
pub(crate) struct Pill {
    text: Arc<Galley>,
    padding: Vec2,
    ground: Color32,
    edge: Stroke,
    ink: Color32,
}

impl Pill {
    /// A pill with `text` in the colour of `role`, at most `room` wide: a longer text ends in
    /// dots.
    pub(crate) fn new(ui: &Ui, kit: &KitTheme, text: &str, role: Role, room: f32) -> Self {
        let metrics = kit.metrics();
        let padding = Vec2::new(metrics.gap_s, metrics.gap_xs * CHIP_PAD_SHARE);
        let ink = kit.color(role);
        let text = RichText::new(one_line(text)).small().color(ink);
        let width = room - padding.x - padding.x;
        let text = WidgetText::from(text).into_galley(
            ui,
            Some(TextWrapMode::Truncate),
            width.max(0.0),
            TextStyle::Small,
        );
        Self {
            text,
            padding,
            ground: kit.soft_ground(role),
            edge: kit.soft_edge(role),
            ink,
        }
    }

    /// The room it takes.
    pub(crate) fn size(&self) -> Vec2 {
        self.text.size() + self.padding + self.padding
    }

    /// Draws it into `rect`, which is as large as [`Self::size`].
    pub(crate) fn paint(self, ui: &Ui, kit: &KitTheme, rect: Rect) {
        // As round as its height allows, unless the person wants square corners.
        let round = f32::midpoint(0.0, rect.height()).min(kit.metrics().radius_l);
        let painter = ui.painter();
        let corner = kit.corner(round);
        painter.rect(rect, corner, self.ground, self.edge, StrokeKind::Inside);
        painter.galley(rect.min + self.padding, self.text, self.ink);
    }
}

/// A small filled pill that says a state or a kind in a word or two, in the colour of `role`.
/// The text says it, so it never rests on the colour alone; assistive technology reads it as a
/// label. A text that is longer than the room ends in dots.
pub fn badge(ui: &mut Ui, text: &str, role: Role) -> Response {
    let kit = theme(ui);
    let pill = Pill::new(ui, &kit, text, role, ui.available_width());
    let (rect, response) = ui.allocate_exact_size(pill.size(), Sense::hover());
    let enabled = ui.is_enabled();
    response.widget_info(|| WidgetInfo::labeled(A11yRole::Label, enabled, one_line(text)));
    if ui.is_rect_visible(rect) {
        pill.paint(ui, &kit, rect);
    }
    response
}
