//! The button of a place to go to, such as an area: its picture with its name, or the picture
//! alone where names have no room. The rail and the header draw the areas with it.

use easylabs_egui_kit::{Icon, a11y, theme};
use easylabs_theme::Role as ColorRole;
use easylabs_workbench::Area;
use egui::accesskit::Role;
use egui::emath::GuiRounding as _;
use egui::{
    Color32, Galley, Label, Rect, RectAlign, Response, Sense, Stroke, TextStyle, TextWrapMode,
    Tooltip, Ui, Vec2, WidgetInfo, WidgetText, pos2, vec2,
};
use std::sync::Arc;

/// The picture of `area`.
pub(crate) fn area_icon(area: Area) -> Icon {
    match area {
        Area::Start => Icon::Start,
        Area::Design => Icon::Design,
        Area::Data => Icon::Data,
        Area::Train => Icon::Train,
        Area::Compare => Icon::Compare,
        Area::Library => Icon::Library,
    }
}

/// The side of a picture that stands beside a name: as high as the name.
pub(super) fn icon_side(ui: &Ui) -> f32 {
    ui.text_style_height(&TextStyle::Button).floor()
}

/// Paints `icon` into the square `rect`.
fn paint_icon(ui: &Ui, icon: Icon, rect: Rect, color: Color32) {
    // Between two pixels its lines would look blurred.
    let corner = rect.min.round_to_pixels(ui.pixels_per_point());
    let rect = Rect::from_min_size(corner, rect.size());
    let width = theme(ui).metrics().stroke.max(rect.height() / 12.0);
    ui.painter()
        .extend(icon.shapes(rect, Stroke::new(width, color)));
}

/// The button of one place.
pub(super) struct PlaceButton<'a> {
    /// Its picture.
    pub(super) icon: Icon,
    /// Its name. A screen reader reads it also where the picture stands alone.
    pub(super) name: &'a str,
    /// Whether this is the place shown now.
    pub(super) shown: bool,
    /// What of the two it shows.
    pub(super) form: Form,
    /// Which edge of the button marks the place shown.
    pub(super) edge: Edge,
}

/// What the button of a place shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Form {
    /// Its picture and its name.
    Both,
    /// Its name alone.
    Name,
    /// Its picture alone.
    Picture,
}

/// The edge of a button that marks the place shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Edge {
    /// The left one, in a column.
    Left,
    /// The lower one, in a row.
    Lower,
}

impl PlaceButton<'_> {
    /// The width it takes when it is `height` high: a square without its name.
    pub(super) fn width(&self, ui: &Ui, height: f32) -> f32 {
        let gap = theme(ui).metrics().gap_s;
        let picture = match self.form {
            Form::Picture => return height,
            Form::Both => icon_side(ui) + gap,
            Form::Name => 0.0,
        };
        let name = self.galley(ui, TextWrapMode::Extend, f32::INFINITY);
        (picture + name.size().x + 2.0 * gap).ceil()
    }

    /// Its name in one line, laid out for `room`.
    fn galley(&self, ui: &Ui, wrap: TextWrapMode, room: f32) -> Arc<Galley> {
        WidgetText::from(self.name).into_galley(ui, Some(wrap), room, TextStyle::Button)
    }

    /// Draws it, `size` large. A name longer than that is cut short; what the pointer shows
    /// when it rests on the button is up to the caller and tells the whole name.
    pub(super) fn show(&self, ui: &mut Ui, size: Vec2) -> Response {
        let (rect, response) = ui.allocate_exact_size(size, Sense::click());
        response.widget_info(|| {
            WidgetInfo::selected(Role::Button, ui.is_enabled(), self.shown, self.name)
        });
        if !ui.is_rect_visible(rect) {
            return response;
        }
        let theme = theme(ui);
        let metrics = theme.metrics();
        let shown = self.shown;
        let corner = theme.corner(metrics.radius_m);
        if shown {
            let fill = theme.color(ColorRole::AccentMuted);
            ui.painter().rect_filled(rect, corner, fill);
            // A bar at its edge says the same to whoever cannot tell the two colours apart.
            let thick = metrics.strong_stroke;
            let bar = match self.edge {
                Edge::Left => Rect::from_center_size(
                    pos2(rect.left() + thick / 2.0, rect.center().y),
                    vec2(thick, rect.height() / 2.0),
                ),
                Edge::Lower => Rect::from_center_size(
                    pos2(rect.center().x, rect.bottom() - thick / 2.0),
                    vec2(rect.width() - 2.0 * metrics.gap_s, thick),
                ),
            };
            let accent = theme.color(ColorRole::Accent);
            ui.painter()
                .rect_filled(bar, theme.corner(metrics.radius_s), accent);
        } else if response.hovered() {
            let fill = theme.color(ColorRole::HoverBg);
            ui.painter().rect_filled(rect, corner, fill);
        }
        let gap = metrics.gap_s;
        let mut start = rect.left() + gap;
        if self.form != Form::Name {
            let side = icon_side(ui);
            let middle = match self.form {
                Form::Picture => rect.center().x,
                Form::Both | Form::Name => start + side / 2.0,
            };
            let square = Vec2::splat(side);
            let place = Rect::from_center_size(pos2(middle, rect.center().y), square);
            let tint = if shown {
                ColorRole::Accent
            } else {
                ColorRole::Text
            };
            paint_icon(ui, self.icon, place, theme.color(tint));
            start += side + gap;
        }
        if self.form != Form::Picture {
            let name = self.galley(ui, TextWrapMode::Truncate, rect.right() - gap - start);
            let at = pos2(start, rect.center().y - name.size().y / 2.0);
            ui.painter().galley(at, name, theme.color(ColorRole::Text));
        }
        response
    }
}

/// Shows `tip` beside `button`, which is called `name`, while the pointer rests on it: below it
/// would hide the next button of a column. A screen reader reads it after the name.
pub(super) fn tip_beside(button: &Response, name: &str, tip: &str) {
    a11y::name(&button.ctx, button.id, name, Some(tip));
    let mut tooltip = Tooltip::for_enabled(button);
    tooltip.popup = tooltip.popup.align(RectAlign::RIGHT);
    tooltip.show(|ui| {
        ui.set_max_width(ui.spacing().tooltip_width);
        ui.add(Label::new(tip));
    });
}
