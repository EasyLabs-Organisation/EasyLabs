//! Groups of which one is chosen: [`segments`] for a few short words side by side, and
//! [`choice_cards`] for choices that need a sentence.
//!
//! Assistive technology knows both as a group of radio buttons, and they answer the keyboard
//! the way such a group does: Tab comes to the one that is chosen and leaves the group again;
//! the arrow keys go to the next one or the one before, around the ends, and choose it.

use crate::display::one_line;
use crate::page::heading_letters;
use crate::theme::proportions::CHOICE_MAX_WIDTH_LINES;
use crate::tile::{card, mark, show_cursor};
use crate::{Icon, KitTheme, a11y, focus, theme};
use easylabs_theme::Role;
use egui::accesskit::Role as A11yRole;
use egui::{
    AsIdSalt, EventFilter, FocusDirection, Galley, Key, Modifiers, Pos2, Rect, Response, RichText,
    Sense, Stroke, StrokeKind, TextStyle, TextWrapMode, Ui, UiBuilder, Vec2, WidgetInfo,
    WidgetText,
};
use std::sync::Arc;

/// One of a few short choices: each a word or two, side by side on one soft ground, the chosen
/// one raised and framed. Sets `current` and returns `true` when the person chose another one.
///
/// `label` names the group for assistive technology; it is not drawn, so a text beside or above
/// should say the same. Where the room is too narrow for one row, the choices take several. For
/// choices that need a sentence there is [`choice_cards`].
///
/// If `current` is none of the `choices`, none of them is shown as chosen.
pub fn segments<T: Copy + PartialEq>(
    ui: &mut Ui,
    id_salt: impl AsIdSalt,
    label: &str,
    current: &mut T,
    choices: &[(T, &str)],
) -> bool {
    let kit = theme(ui);
    let before = choices.iter().position(|(value, _)| *value == *current);
    let names: Vec<&str> = choices.iter().map(|(_, name)| *name).collect();
    let now = group(ui, id_salt, label, names.len(), |ui| {
        track(ui, &kit, &names, before)
    });
    take(current, before, now, |index| choices[index].0)
}

/// One of the choices of [`choice_cards`].
#[derive(Debug, Clone, Copy)]
pub struct Choice<'a, T> {
    /// What `current` becomes when it is chosen.
    pub value: T,
    /// What it is called, in a word or two.
    pub title: &'a str,
    /// What it means, in a sentence; may be empty.
    pub text: &'a str,
    /// A picture beside the title.
    pub icon: Option<Icon>,
    /// Whether it can be chosen now. What cannot is shown faintly; its text should say why.
    pub enabled: bool,
}

/// One of a few choices that need a sentence: each a card with a mark, its title and its text,
/// one below the other. Sets `current` and returns `true` when the person chose another one.
///
/// `label` names the group for assistive technology; it is not drawn. A long text takes more
/// lines. If `current` is none of the `choices`, none of them is shown as chosen.
pub fn choice_cards<T: Copy + PartialEq>(
    ui: &mut Ui,
    id_salt: impl AsIdSalt,
    label: &str,
    current: &mut T,
    choices: &[Choice<'_, T>],
) -> bool {
    let kit = theme(ui);
    let before = choices.iter().position(|choice| choice.value == *current);
    let now = group(ui, id_salt, label, choices.len(), |ui| {
        cards(ui, &kit, choices, before)
    });
    take(current, before, now, |index| choices[index].value)
}

/// Sets `current` to the value of the choice that is chosen `now`, if that is another one than
/// `before`; says whether it is.
fn take<T>(
    current: &mut T,
    before: Option<usize>,
    now: Option<usize>,
    value: impl FnOnce(usize) -> T,
) -> bool {
    match now {
        Some(index) if before != now => {
            *current = value(index);
            true
        }
        _ => false,
    }
}

/// Runs `add` as the group `label` of `count` radio buttons; gives what it gives: the index of
/// the one that is chosen now.
fn group(
    ui: &mut Ui,
    id_salt: impl AsIdSalt,
    label: &str,
    count: usize,
    add: impl FnOnce(&mut Ui) -> Option<usize>,
) -> Option<usize> {
    if count == 0 {
        return None;
    }
    let scope = ui.push_id(id_salt, |ui| {
        a11y::named_scope(ui, A11yRole::RadioGroup, label, None, add)
    });
    let scope = scope.inner;
    ui.ctx()
        .accesskit_node_builder(scope.response.id, |node| node.set_size_of_set(count));
    scope.inner
}

/// The place of one radio button of a group, and what it is called.
struct Spot<'a> {
    place: Rect,
    /// How round its corners are.
    radius: f32,
    name: &'a str,
    text: &'a str,
    enabled: bool,
}

/// The radio buttons of a group in one frame: each with the `Ui` it is painted into.
struct Buttons {
    each: Vec<(Ui, Response)>,
    /// The index of the one that is chosen now, after what the person did in this frame.
    chosen: Option<usize>,
}

/// Makes every place of `spots` a radio button of the group `ui`, of which `chosen` is the one
/// chosen so far. Paints nothing: which one is chosen is known only after all of them were
/// asked, and painting before that would show two of them chosen for one frame.
fn radio_buttons(ui: &mut Ui, spots: &[Spot<'_>], mut chosen: Option<usize>) -> Buttons {
    let ids = ui.scope_id();
    let id = |index: usize| ids.with(("option", index));

    // The arrow keys go on from the button that has the focus.
    let focused = ui.memory(|memory| memory.focused());
    let focused = (0..spots.len()).find(|&index| focused == Some(id(index)));
    if let Some(next) = focused.and_then(|from| arrow_keys(ui, spots, from)) {
        chosen = Some(next);
        ui.memory_mut(|memory| {
            // egui reads the same key as the wish to go to whatever stands on that side.
            memory.move_focus(FocusDirection::None);
            memory.request_focus(id(next));
        });
    }

    // Tab stops once in the group: at the one that is chosen, else at the first.
    let stop = chosen
        .filter(|&index| spots[index].enabled)
        .or_else(|| spots.iter().position(|spot| spot.enabled));
    let mut each = Vec::with_capacity(spots.len());
    for (index, spot) in spots.iter().enumerate() {
        let builder = UiBuilder::new().id_salt(index).max_rect(spot.place);
        let mut button = ui.new_child(builder);
        if !spot.enabled {
            button.disable();
        }
        let id = id(index);
        // One that has the focus keeps it, also when the program chooses another one.
        let reached = stop == Some(index) || button.memory(|memory| memory.has_focus(id));
        let sense = if reached {
            Sense::click()
        } else {
            Sense::CLICK
        };
        let response = button.interact(spot.place, id, sense);
        each.push((button, response));
    }
    if let Some(clicked) = each.iter().position(|(_, response)| response.clicked()) {
        chosen = Some(clicked);
        if focused.is_some_and(|focused| focused != clicked) {
            ui.memory_mut(|memory| memory.request_focus(id(clicked)));
        }
    }

    for (index, (button, response)) in each.iter().enumerate() {
        let spot = &spots[index];
        let name = one_line(spot.name);
        let enabled = button.is_enabled();
        let selected = chosen == Some(index);
        response
            .widget_info(|| WidgetInfo::selected(A11yRole::RadioButton, enabled, selected, &name));
        let ctx = button.ctx();
        a11y::name(ctx, response.id, &name, Some(spot.text));
        ctx.accesskit_node_builder(response.id, |node| node.set_position_in_set(index));
        focus::round_ring(ctx, response.id, spot.radius);
        ctx.memory_mut(|memory| {
            let arrows_stay = EventFilter {
                horizontal_arrows: true,
                vertical_arrows: true,
                ..EventFilter::default()
            };
            memory.set_focus_lock_filter(response.id, arrows_stay);
        });
        show_cursor(button, response);
    }
    Buttons { each, chosen }
}

/// Where the arrow keys pressed in this frame lead from the button `from`: over those that can
/// be chosen, around the ends. `None` if none was pressed.
fn arrow_keys(ui: &Ui, spots: &[Spot<'_>], from: usize) -> Option<usize> {
    let open: Vec<usize> = (0..spots.len())
        .filter(|&index| ui.is_enabled() && spots[index].enabled)
        .collect();
    let mut at = open.iter().position(|&index| index == from)?;
    let last = open.len() - 1;
    let mut pressed = false;
    ui.input_mut(|input| {
        if input.modifiers.any() {
            return;
        }
        for key in [Key::ArrowRight, Key::ArrowDown] {
            for _ in 0..input.count_and_consume_key(Modifiers::NONE, key) {
                at = if at == last { 0 } else { at + 1 };
                pressed = true;
            }
        }
        for key in [Key::ArrowLeft, Key::ArrowUp] {
            for _ in 0..input.count_and_consume_key(Modifiers::NONE, key) {
                at = if at == 0 { last } else { at - 1 };
                pressed = true;
            }
        }
    });
    pressed.then(|| open[at])
}

/// The segments named `names` on their ground; gives the index of the one that is chosen now.
fn track(ui: &mut Ui, kit: &KitTheme, names: &[&str], chosen: Option<usize>) -> Option<usize> {
    let metrics = kit.metrics();
    // As much room beside a word as a button has.
    let padding = ui.spacing().button_padding;
    let (sides, ends) = (padding.x + padding.x, padding.y + padding.y);
    let word = |name: &str, wrap: TextWrapMode, width: f32| {
        let text = WidgetText::from(RichText::new(one_line(name)));
        text.into_galley(ui, Some(wrap), width, TextStyle::Button)
    };
    let mut words: Vec<Arc<Galley>> = names
        .iter()
        .map(|name| word(name, TextWrapMode::Extend, f32::INFINITY))
        .collect();
    let widths: Vec<f32> = words
        .iter()
        .map(|word| (word.size().x + sides).max(metrics.min_interactive).ceil())
        .collect();
    let columns = columns(&widths, ui.available_width().floor());
    for (index, own) in words.iter_mut().enumerate() {
        // Alone in its row and still wider than the room: it takes more lines.
        let room = columns[index % columns.len()] - sides;
        if own.size().x > room {
            *own = word(names[index], TextWrapMode::Wrap, room.max(1.0));
        }
    }
    let rows: Vec<f32> = words
        .chunks(columns.len())
        .map(|row| {
            row.iter()
                .map(|word| word.size().y + ends)
                .fold(metrics.min_interactive, f32::max)
                .ceil()
        })
        .collect();

    let size = Vec2::new(columns.iter().sum(), rows.iter().sum());
    let (_, room) = ui.allocate_space(size);
    let ground = Rect::from_min_size(room.min, size);
    let mut spots = Vec::with_capacity(names.len());
    let mut corner = ground.min;
    for (names, height) in names.chunks(columns.len()).zip(&rows) {
        corner.x = ground.left();
        for (name, width) in names.iter().zip(&columns) {
            spots.push(Spot {
                place: Rect::from_min_size(corner, Vec2::new(*width, *height)),
                radius: metrics.radius_s,
                name,
                text: "",
                enabled: true,
            });
            corner.x += width;
        }
        corner.y += height;
    }

    let buttons = radio_buttons(ui, &spots, chosen);
    if ui.is_rect_visible(ground) {
        ui.painter().rect(
            ground,
            kit.corner(metrics.radius_s),
            // The quiet fill of a button.
            ui.visuals().widgets.inactive.weak_bg_fill,
            kit.soft_edge(Role::BorderStrong),
            StrokeKind::Inside,
        );
        for (index, (button, response)) in buttons.each.iter().enumerate() {
            let selected = buttons.chosen == Some(index);
            segment(button, kit, spots[index].place, response, selected);
            let ink = if selected || response.hovered() {
                kit.color(Role::Text)
            } else {
                kit.color(Role::TextMuted)
            };
            let word = Arc::clone(&words[index]);
            let place = Rect::from_center_size(spots[index].place.center(), word.size());
            button.painter().galley(place.min, word, ink);
        }
    }
    buttons.chosen
}

/// How wide the segments beside each other are, for words that need `widths` in a room of
/// `room`. All of them stand in one row, if they fit: equally wide, or each as wide as its word
/// needs. Else they stand in several rows that hold about equally many.
fn columns(widths: &[f32], room: f32) -> Vec<f32> {
    let count = widths.len();
    let widest = widths.iter().copied().fold(1.0, f32::max);
    if widest * count as f32 <= room {
        return vec![widest; count];
    }
    if widths.iter().sum::<f32>() <= room {
        return widths.to_vec();
    }
    let fit = ((room / widest).floor() as usize).clamp(1, count);
    let rows = count.div_ceil(fit);
    vec![widest.min(room).max(1.0); count.div_ceil(rows)]
}

/// The ground of one segment at `place`: raised and framed when it is `selected`, soft under the
/// pointer.
fn segment(ui: &Ui, kit: &KitTheme, place: Rect, response: &Response, selected: bool) {
    let metrics = kit.metrics();
    // Asked for in every frame, so that the ground also fades out again.
    let pointed = ui
        .ctx()
        .animate_bool_responsive(response.id, response.hovered());
    let (ground, edge) = if selected {
        let edge = Stroke::new(metrics.stroke, kit.color(Role::Accent));
        (kit.chosen_ground(), edge)
    } else if response.is_pointer_button_down_on() {
        (kit.color(Role::AccentMuted), Stroke::NONE)
    } else {
        let soft = kit.color(Role::HoverBg).gamma_multiply(pointed);
        (soft, Stroke::NONE)
    };
    let inside = metrics.hairline + metrics.hairline;
    let corner = kit.corner((metrics.radius_s - inside).max(0.0));
    let place = place.shrink(inside);
    ui.painter()
        .rect(place, corner, ground, edge, StrokeKind::Inside);
}

/// The cards of `choices` one below the other; gives the index of the one that is chosen now.
fn cards<T>(
    ui: &mut Ui,
    kit: &KitTheme,
    choices: &[Choice<'_, T>],
    chosen: Option<usize>,
) -> Option<usize> {
    let metrics = kit.metrics();
    let line = ui.text_style_height(&TextStyle::Body);
    let width = ui.available_width().min(line * CHOICE_MAX_WIDTH_LINES);
    let width = width.floor().max(1.0);
    // The texts begin below each other, whether their own card has a picture or not.
    let icon_side = kit.fonts().heading;
    let icon_room = if choices.iter().any(|choice| choice.icon.is_some()) {
        icon_side + metrics.gap_s
    } else {
        0.0
    };
    let before_text = metrics.gap_m + line + metrics.gap_s + icon_room;
    let text_room = (width - before_text - metrics.gap_m).max(1.0);
    let wrapped = |text: RichText, role: Role| {
        let text = WidgetText::from(text.color(kit.color(role)));
        text.into_galley(ui, Some(TextWrapMode::Wrap), text_room, TextStyle::Body)
    };
    let texts: Vec<(Arc<Galley>, Option<Arc<Galley>>)> = choices
        .iter()
        .map(|choice| {
            let title = RichText::new(one_line(choice.title)).family(heading_letters(ui));
            let text = (!choice.text.is_empty()).then(|| {
                let text = RichText::new(one_line(choice.text));
                wrapped(text, Role::TextMuted)
            });
            (wrapped(title, Role::Text), text)
        })
        .collect();
    let heights: Vec<f32> = texts
        .iter()
        .map(|(title, text)| {
            let text = text.as_ref().map_or(0.0, |text| text.size().y);
            let content = title.size().y + text + metrics.gap_m + metrics.gap_m;
            content.max(metrics.min_interactive).ceil()
        })
        .collect();

    let gap = metrics.gap_s.round();
    let height = heights.iter().map(|height| height + gap).sum::<f32>() - gap;
    let (_, room) = ui.allocate_space(Vec2::new(width, height));
    let mut spots = Vec::with_capacity(choices.len());
    let mut corner = room.min;
    for (choice, height) in choices.iter().zip(&heights) {
        spots.push(Spot {
            place: Rect::from_min_size(corner, Vec2::new(width, *height)),
            radius: metrics.radius_m,
            name: choice.title,
            text: choice.text,
            enabled: choice.enabled,
        });
        corner.y += height + gap;
    }

    let buttons = radio_buttons(ui, &spots, chosen);
    for (index, ((button, response), (title, text))) in buttons.each.iter().zip(texts).enumerate() {
        let place = spots[index].place;
        if !button.is_rect_visible(place) {
            continue;
        }
        let selected = buttons.chosen == Some(index);
        card(button, kit, place, response, selected);
        // The mark and the picture stand beside the first line of the title.
        let mut at = place.min + Vec2::splat(metrics.gap_m);
        let room = Rect::from_min_size(at, Vec2::splat(line));
        mark(button, kit, room, response, selected);
        at.x += line + metrics.gap_s;
        if let Some(icon) = choices[index].icon {
            let role = if selected {
                Role::Accent
            } else {
                Role::TextMuted
            };
            let beside = Rect::from_min_size(at, Vec2::new(icon_side, line));
            let picture = Rect::from_center_size(beside.center(), Vec2::splat(icon_side));
            icon.paint(button, picture, kit.color(role));
        }
        at.x += icon_room;
        // The text of each galley brings its own colour.
        let ink = kit.color(Role::Text);
        let below = Pos2::new(at.x, at.y + title.size().y);
        button.painter().galley(at, title, ink);
        if let Some(text) = text {
            button.painter().galley(below, text, ink);
        }
    }
    buttons.chosen
}
