//! The rail on the left: the way to every area, each with its picture and its name. In a
//! narrow window, and where larger text would make the names take too much of it, the pictures
//! stand alone; the tip of a button then tells its name.

use super::dock::NARROW_BREAKPOINT;
use super::place::{Edge, Form, PlaceButton, area_icon, icon_side, tip_beside};
use super::{Intent, area_name, area_tooltip, button_height};
use crate::UiTexts;
use easylabs_egui_kit::{a11y, theme};
use easylabs_theme::Role as ColorRole;
use easylabs_workbench::{ActionId, Area, Keymap};
use egui::accesskit::Role;
use egui::{Frame, ScrollArea, Ui, vec2};

/// The least width of the rail with its names, in points before the scale.
const RAIL_WIDTH: f32 = 148.0;

/// The share of the window the rail takes at most with its names.
const NAMES_SHARE: f32 = 0.25;

/// Draws the rail: one button per area, of which `area` is the one shown.
pub fn rail(ui: &mut Ui, texts: &UiTexts, keymap: &Keymap, area: Area, intents: &mut Vec<Intent>) {
    let theme = theme(ui);
    let metrics = *theme.metrics();
    let frame = Frame::new()
        .fill(theme.color(ColorRole::HeaderBg))
        .inner_margin(theme.margin(metrics.gap_s));
    let names = Area::ALL.map(|area| area_name(texts, area));
    let height = (icon_side(ui) + 2.0 * metrics.gap_s).max(button_height(ui));

    // The margins, and the line between the rail and the areas.
    let line = ui.visuals().widgets.noninteractive.bg_stroke.width.round();
    let around = frame.total_margin().sum().x + line;
    let longest = names
        .iter()
        .map(|name| {
            let button = PlaceButton {
                icon: area_icon(area),
                name,
                shown: false,
                form: Form::Both,
                edge: Edge::Left,
            };
            button.width(ui, height)
        })
        .fold(0.0, f32::max);
    let with_names = (longest + around).max(RAIL_WIDTH);
    let window = ui.ctx().content_rect().width();
    let named = window >= NARROW_BREAKPOINT && with_names <= window * NAMES_SHARE;
    let (form, width) = if named {
        (Form::Both, with_names)
    } else {
        (Form::Picture, height + around)
    };

    egui::Panel::left("easylabs.rail")
        .exact_size(width)
        .resizable(false)
        .frame(frame)
        .show(ui, |ui| {
            a11y::named_scope(ui, Role::Region, &texts.text("shell.areas"), None, |ui| {
                // A window too low for every button scrolls the rail.
                ScrollArea::vertical()
                    .id_salt("easylabs.rail.scroll")
                    .auto_shrink(false)
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = metrics.gap_xs;
                        let size = vec2(ui.available_width(), height);
                        for (shown, name) in Area::ALL.into_iter().zip(&names) {
                            let button = PlaceButton {
                                icon: area_icon(shown),
                                name,
                                shown: shown == area,
                                form,
                                edge: Edge::Left,
                            };
                            let button = button.show(ui, size);
                            tip_beside(&button, name, &area_tooltip(texts, keymap, shown));
                            if button.clicked() {
                                intents.push(Intent::Run(ActionId::GoTo(shown)));
                            }
                        }
                    });
            });
        });
}
