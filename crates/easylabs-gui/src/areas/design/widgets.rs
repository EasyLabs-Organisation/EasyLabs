//! The drawn controls of the area: a parameter as one compact row (title on the left, or above
//! in a narrow pane, a small control on the right, help below), the header of a part of the
//! inspector that folds, the lines of a menu, a step of a checklist as a circle, and the tip
//! on the canvas.

use super::look::{Icon, one_row, paint_icon, safe};
use easylabs_api::ParamKind;
use easylabs_egui_kit::{Sign, a11y, focus, sign, status_line, theme};
use easylabs_theme::Role;
use egui::{
    Align, Align2, CornerRadius, FontId, Frame, Galley, Label, Layout, Rect, Response, RichText,
    Sense, Stroke, StrokeKind, TextEdit, TextStyle, TextWrapMode, Ui, Vec2, WidgetInfo, WidgetText,
    pos2, vec2,
};
use std::sync::Arc;

/// How a parameter row is shown.
pub struct ParamRow<'a> {
    /// The name of the parameter in files. Assistive technology reads it with the summary
    /// where it is not the title.
    pub name: &'a str,
    /// Whether the name stands small behind the title where the two differ: for experts, who
    /// meet it in files.
    pub show_name: bool,
    /// What the parameter is called; also the accessible name of its control.
    pub title: &'a str,
    /// What the parameter does, in one line below.
    pub summary: &'a str,
    /// The kind of value.
    pub kind: ParamKind,
    /// The default value as text, shown greyed in an empty field.
    pub default: &'a str,
    /// Whether the value is set (not the default).
    pub set: bool,
    /// Why the typed value was refused, if it was.
    pub refused: Option<&'a str>,
    /// The accessible names of the two buttons of a whole number.
    pub less: &'a str,
    /// See `less`.
    pub more: &'a str,
}

/// What happened in a parameter row this frame.
pub struct RowResponse {
    /// The text input or the control; takes the focus when asked to.
    pub response: Response,
    /// The text changed this frame.
    pub changed: bool,
    /// The value is final: the field lost the focus, or a switch or step button was used.
    pub committed: bool,
}

/// Draws one parameter as a row; `text` is the value as typed. The title, the name, the summary
/// and the refusal are shown, and handed to assistive technology, as one safe line: they may
/// come from the files of a project.
pub fn param_row(ui: &mut Ui, text: &mut String, row: &ParamRow<'_>) -> RowResponse {
    let kit = theme(ui);
    let metrics = *kit.metrics();
    let summary = safe(row.summary);
    let refused = row.refused.map(safe);
    ui.vertical(|ui| {
        ui.add_space(metrics.gap_xs);
        let result = named_control(ui, text, row);
        let name = (row.name != row.title).then(|| format!("{}:", safe(row.name)));
        let description = [name.as_deref(), Some(summary.as_str()), refused.as_deref()]
            .into_iter()
            .flatten()
            .filter(|part| !part.is_empty())
            .collect::<Vec<_>>()
            .join(" ");
        ui.ctx().accesskit_node_builder(result.response.id, |node| {
            if description.is_empty() {
                node.clear_description();
            } else {
                node.set_description(description.as_str());
            }
            if refused.is_some() {
                node.set_invalid(egui::accesskit::Invalid::True);
            }
        });
        if !summary.is_empty() {
            ui.add(
                Label::new(
                    RichText::new(summary.as_str())
                        .small()
                        .color(kit.color(Role::TextMuted)),
                )
                .wrap(),
            );
        }
        if let Some(message) = refused {
            status_line(ui, Sign::Problem, &message);
        }
        ui.add_space(metrics.gap_xs);
        result
    })
    .inner
}

/// The title of the parameter and its control beside each other, or the title above the control
/// where it would be torn into small pieces beside it.
fn named_control(ui: &mut Ui, text: &mut String, row: &ParamRow<'_>) -> RowResponse {
    let taken = control_width(ui, row.kind) + ui.spacing().item_spacing.x;
    let room = (ui.available_width() - taken).max(1.0);
    if !stands_beside(ui, row, room) {
        let label = ui.horizontal(|ui| {
            let width = ui.available_width();
            title_ui(ui, row, width)
        });
        let label = label.inner.id;
        return ui.horizontal(|ui| control_ui(ui, text, row, label)).inner;
    }
    ui.horizontal(|ui| {
        let label = title_ui(ui, row, room);
        control_ui(ui, text, row, label.id)
    })
    .inner
}

/// The control of the row, at the right end of the rest of the line.
fn control_ui(ui: &mut Ui, text: &mut String, row: &ParamRow<'_>, label: egui::Id) -> RowResponse {
    ui.with_layout(Layout::right_to_left(Align::Center), |ui| match row.kind {
        ParamKind::Bool => switch(ui, text, row, label),
        ParamKind::Int => stepper(ui, text, row, label),
        _ => field(ui, text, row, label, FIELD_WIDTH),
    })
    .inner
}

/// Whether the title of the row can be read beside its control, in a column `room` wide: on few
/// lines, with every word whole.
fn stands_beside(ui: &Ui, row: &ParamRow<'_>, room: f32) -> bool {
    let title = safe(row.title);
    let strong = |text: &str| WidgetText::from(RichText::new(text).strong());
    let mut words = title.split_whitespace();
    let whole = words.all(|word| one_row(ui, strong(word), TextStyle::Body).size().x <= room);
    let mode = Some(TextWrapMode::Wrap);
    let title = strong(&title).into_galley(ui, mode, room, TextStyle::Body);
    whole && title.rows.len() <= TITLE_MOST_LINES
}

/// On more lines than this beside its control, a title stands above it.
const TITLE_MOST_LINES: usize = 3;
/// The width of the field of a whole number.
const NUMBER_WIDTH: f32 = 56.0;
/// The width of the field of any other value.
const FIELD_WIDTH: f32 = 132.0;

/// How much of a row the control of a parameter of `kind` takes.
fn control_width(ui: &Ui, kind: ParamKind) -> f32 {
    let metrics = *theme(ui).metrics();
    let line = ui.spacing().interact_size.y;
    let frame = 2.0 * (metrics.gap_xs + metrics.stroke);
    match kind {
        ParamKind::Bool => line * 0.8 * 1.8,
        ParamKind::Int => NUMBER_WIDTH + frame + 2.0 * (line + ui.spacing().item_spacing.x),
        _ => FIELD_WIDTH + frame,
    }
}

/// The title of the parameter in a column `room` wide, on as many lines as it needs, and its name
/// if that is to be shown and is another one: behind the title, or below it where it does not fit
/// there. Gives the title, which labels the control.
fn title_ui(ui: &mut Ui, row: &ParamRow<'_>, room: f32) -> Response {
    let kit = theme(ui);
    let muted = kit.color(Role::TextMuted);
    let laid_out = |ui: &Ui, text: RichText| {
        let mode = Some(TextWrapMode::Wrap);
        WidgetText::from(text).into_galley(ui, mode, room, TextStyle::Body)
    };
    let title = RichText::new(safe(row.title)).strong();
    let title = if row.set { title } else { title.color(muted) };
    let title = laid_out(ui, title);
    if !row.show_name || row.name == row.title {
        return ui.add(Label::new(title).selectable(false));
    }
    let name = RichText::new(safe(row.name)).monospace();
    let name = laid_out(ui, name.size(kit.fonts().small).color(muted));
    let left = room - title.size().x - ui.spacing().item_spacing.x;
    let beside = name.size().x <= left;
    let both = |ui: &mut Ui| {
        let label = ui.add(Label::new(title).selectable(false));
        ui.add(Label::new(name).selectable(false));
        label
    };
    if beside {
        both(ui)
    } else {
        ui.vertical(both).inner
    }
}

/// A small text field of `width`, framed like the fields of the kit.
fn field(
    ui: &mut Ui,
    text: &mut String,
    row: &ParamRow<'_>,
    label: egui::Id,
    width: f32,
) -> RowResponse {
    let kit = theme(ui);
    let metrics = *kit.metrics();
    // A refused value has the edge of a problem; the line below the field says it with the
    // sign of the kit.
    let edge = if row.refused.is_some() {
        Stroke::new(metrics.stroke, kit.color(Sign::Problem.role()))
    } else {
        Stroke::new(metrics.hairline, kit.color(Role::BorderStrong))
    };
    let frame = Frame::new()
        .fill(kit.color(Role::InsetBg))
        .stroke(edge)
        .corner_radius(kit.corner(metrics.radius_s))
        .inner_margin(kit.margin_xy(metrics.gap_xs, 2.0));
    let response = ui
        .add(
            TextEdit::singleline(text)
                .hint_text(row.default.to_owned())
                .desired_width(width)
                .align(Align2::RIGHT_CENTER)
                .font(egui::TextStyle::Monospace)
                .frame(frame),
        )
        .labelled_by(label);
    RowResponse {
        changed: response.changed(),
        committed: committed_once(ui, &response),
        response,
    }
}

/// A whole number: − field +.
fn stepper(ui: &mut Ui, text: &mut String, row: &ParamRow<'_>, label: egui::Id) -> RowResponse {
    let current = || {
        let shown = if text.trim().is_empty() {
            row.default
        } else {
            text.as_str()
        };
        shown.trim().parse::<i64>().ok()
    };
    let more = step_button(
        ui,
        "+",
        row.more,
        current().is_some() || text.trim().is_empty(),
    );
    let more_clicked = more.clicked();
    let start = current();
    // Laid out right to left: the field stands between the buttons.
    let mut result = field(ui, text, row, label, NUMBER_WIDTH);
    let less = step_button(ui, "\u{2212}", row.less, start.is_some());
    let step = match (less.clicked(), more_clicked) {
        (true, false) => Some(-1),
        (false, true) => Some(1),
        _ => None,
    };
    if let Some(step) = step {
        let from = start.unwrap_or(0);
        *text = from.saturating_add(step).to_string();
        result.changed = true;
        result.committed = true;
    }
    result
}

/// A small square button with `sign`, named `name`.
fn step_button(ui: &mut Ui, sign: &str, name: &str, enabled: bool) -> Response {
    let kit = theme(ui);
    let metrics = *kit.metrics();
    let side = ui.spacing().interact_size.y;
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, response) = ui.allocate_exact_size(vec2(side, side), sense);
    response.widget_info(|| WidgetInfo::labeled(egui::Role::Button, enabled, name));
    a11y::name(ui.ctx(), response.id, name, None);
    focus::draws_own_focus(ui.ctx(), response.id);
    let painter = ui.painter();
    let fill = if enabled && (response.hovered() || response.has_focus()) {
        kit.color(Role::HoverBg)
    } else {
        kit.color(Role::RaisedBg)
    };
    painter.rect(
        rect,
        kit.corner(metrics.radius_s),
        fill,
        Stroke::new(metrics.hairline, kit.color(Role::Border)),
        StrokeKind::Inside,
    );
    let ink = if enabled {
        kit.color(Role::Text)
    } else {
        kit.color(Role::TextDisabled)
    };
    painter.text(
        rect.center(),
        Align2::CENTER_CENTER,
        sign,
        FontId::proportional(kit.fonts().body),
        ink,
    );
    if response.has_focus() {
        focus::paint_ring(painter, &kit, rect);
    }
    response.on_hover_text(name)
}

/// A switch for a yes-or-no value; the text becomes `true` or `false`.
fn switch(ui: &mut Ui, text: &mut String, row: &ParamRow<'_>, label: egui::Id) -> RowResponse {
    let kit = theme(ui);
    let metrics = *kit.metrics();
    let shown = if text.trim().is_empty() {
        row.default
    } else {
        text.as_str()
    };
    let on = shown.trim() == "true";
    let height = ui.spacing().interact_size.y * 0.8;
    let (rect, response) = ui.allocate_exact_size(vec2(height * 1.8, height), Sense::click());
    let response = response.labelled_by(label);
    response.widget_info(|| WidgetInfo::selected(egui::Role::Switch, true, on, safe(row.title)));
    a11y::name(ui.ctx(), response.id, row.title, None);
    focus::draws_own_focus(ui.ctx(), response.id);
    let painter = ui.painter();
    let radius = CornerRadius::same((height / 2.0) as u8);
    let (track, knob) = if on {
        (kit.color(Role::Accent), kit.color(Role::TextOnAccent))
    } else {
        (kit.color(Role::InsetBg), kit.color(Role::TextMuted))
    };
    painter.rect(
        rect,
        radius,
        track,
        Stroke::new(metrics.hairline, kit.color(Role::BorderStrong)),
        StrokeKind::Inside,
    );
    let x = if on {
        rect.right() - height / 2.0
    } else {
        rect.left() + height / 2.0
    };
    painter.circle_filled(pos2(x, rect.center().y), height / 2.0 - 3.0, knob);
    if response.has_focus() {
        focus::paint_ring(painter, &kit, rect);
    }
    let clicked = response.clicked();
    if clicked {
        *text = (!on).to_string();
    }
    RowResponse {
        response,
        changed: clicked,
        committed: clicked,
    }
}

/// Whether the input lost the focus, reported once per loss (egui reports the loss for up
/// to two frames).
fn committed_once(ui: &Ui, response: &Response) -> bool {
    let key = response.id.with("design_committed");
    let lost = response.lost_focus();
    let reported = ui.data(|data| data.get_temp::<bool>(key)).unwrap_or(false);
    if lost != reported {
        ui.data_mut(|data| {
            if lost {
                data.insert_temp(key, true);
            } else {
                data.remove_temp::<bool>(key);
            }
        });
    }
    lost && !reported
}

/// The header of a part of the inspector that folds: title, `note` on the right, and an arrow;
/// a click opens or closes it. In a narrow inspector a long title takes more lines, and a note
/// without room beside it stands below it. Gives whether it is open.
pub fn fold_header(
    ui: &mut Ui,
    id: egui::Id,
    title: &str,
    note: &str,
    open_at_first: bool,
) -> bool {
    let kit = theme(ui);
    let metrics = *kit.metrics();
    let mut open = ui
        .data(|data| data.get_temp::<bool>(id))
        .unwrap_or(open_at_first);
    // From the right edge: the end of the words, and the middle of the arrow.
    let arrow_right = metrics.gap_s + 4.0;
    let words_right = arrow_right + metrics.gap_s + 6.0;
    let words_room = (ui.available_width() - words_right).max(1.0);
    let laid_out = |text: &str, size: f32, role: Role| {
        let font = FontId::proportional(size);
        ui.painter()
            .layout(text.to_owned(), font, kit.color(role), words_room)
    };
    let title_text = laid_out(title, kit.fonts().body, Role::Text);
    let note_text = (!note.is_empty()).then(|| laid_out(note, kit.fonts().small, Role::TextMuted));
    let note_size = note_text.as_ref().map_or(Vec2::ZERO, |note| note.size());
    let beside = title_text.size().x + metrics.gap_s + note_size.x <= words_room;
    let words_height = if beside {
        title_text.size().y.max(note_size.y)
    } else {
        title_text.size().y + note_size.y
    };
    let height = metrics
        .min_interactive
        .max(kit.fonts().body * 2.2)
        .max(words_height + 2.0 * metrics.gap_xs);
    let (rect, response) =
        ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::click());
    let name = if note.is_empty() {
        title.to_owned()
    } else {
        format!("{title}, {note}")
    };
    response.widget_info(|| WidgetInfo::labeled(egui::Role::Button, true, &name));
    a11y::name(ui.ctx(), response.id, &name, None);
    ui.ctx()
        .accesskit_node_builder(response.id, |node| node.set_expanded(open));
    focus::draws_own_focus(ui.ctx(), response.id);
    if response.clicked() {
        open = !open;
        ui.data_mut(|data| data.insert_temp(id, open));
    }
    let painter = ui.painter();
    if response.hovered() || response.has_focus() {
        painter.rect_filled(rect, kit.corner(metrics.radius_s), kit.color(Role::HoverBg));
    }
    painter.line_segment(
        [rect.left_top(), rect.right_top()],
        Stroke::new(metrics.hairline, kit.color(Role::Border)),
    );
    let arrow = rect.right() - arrow_right;
    let y = rect.center().y;
    let words = Rect::from_min_max(
        pos2(rect.left(), y - words_height / 2.0),
        pos2(rect.right() - words_right, y + words_height / 2.0),
    );
    let (title_place, note_place) = if beside {
        (Align2::LEFT_CENTER, Align2::RIGHT_CENTER)
    } else {
        (Align2::LEFT_TOP, Align2::LEFT_BOTTOM)
    };
    let title_at = title_place.align_size_within_rect(title_text.size(), words);
    painter.galley(title_at.min, title_text, kit.color(Role::Text));
    if let Some(note_text) = note_text {
        let note_at = note_place.align_size_within_rect(note_size, words);
        painter.galley(note_at.min, note_text, kit.color(Role::TextMuted));
    }
    let ink = Stroke::new(1.5, kit.color(Role::TextMuted));
    if open {
        painter.line(
            vec![
                pos2(arrow - 4.0, y - 2.0),
                pos2(arrow, y + 2.0),
                pos2(arrow + 4.0, y - 2.0),
            ],
            ink,
        );
    } else {
        painter.line(
            vec![
                pos2(arrow - 2.0, y - 4.0),
                pos2(arrow + 2.0, y),
                pos2(arrow - 2.0, y + 4.0),
            ],
            ink,
        );
    }
    if response.has_focus() {
        focus::paint_ring(painter, &kit, rect);
    }
    open
}

/// One line of a menu: a picture, words, and at the right end the key that does the same.
pub struct MenuRow {
    /// The picture.
    pub icon: Icon,
    /// The words; also the accessible name.
    pub text: String,
    /// The key that does the same, as the keyboard has it; empty for none.
    pub key: String,
    /// What it does, for the tip and the description; empty where the words say it.
    pub hint: String,
    /// Whether it can be chosen now.
    pub enabled: bool,
    /// For one of several choices: whether it is the one in force.
    pub chosen: Option<bool>,
    /// Whether a line sets it apart from what stands above.
    pub apart: bool,
}

impl MenuRow {
    /// A line that can be chosen, with nothing but its picture and its words.
    pub fn new(icon: Icon, text: String) -> Self {
        Self {
            icon,
            text,
            key: String::new(),
            hint: String::new(),
            enabled: true,
            chosen: None,
            apart: false,
        }
    }

    /// The words, in several lines where they need more than `room`.
    fn words(&self, ui: &Ui, room: f32) -> Arc<Galley> {
        let words = RichText::new(&self.text);
        let line = one_row(ui, words.clone(), TextStyle::Body);
        if line.size().x <= room + 0.5 {
            return line;
        }
        let wrap = Some(TextWrapMode::Wrap);
        WidgetText::from(words).into_galley(ui, wrap, room, TextStyle::Body)
    }

    /// The key, laid out on one line.
    fn key_line(&self, ui: &Ui) -> Arc<Galley> {
        let key = RichText::new(&self.key).small();
        let key = key.color(theme(ui).color(Role::TextMuted));
        one_row(ui, key, TextStyle::Small)
    }

    /// The width that is not for the words: the picture, the key and the room around them.
    fn beside_the_words(&self, ui: &Ui) -> f32 {
        let metrics = *theme(ui).metrics();
        let key = if self.key.is_empty() {
            0.0
        } else {
            metrics.gap_l + self.key_line(ui).size().x
        };
        let picture = ui.text_style_height(&TextStyle::Body);
        3.0 * metrics.gap_s + picture + key
    }

    /// How wide the line is with everything on it, the words in one line.
    fn width(&self, ui: &Ui) -> f32 {
        self.beside_the_words(ui) + self.words(ui, f32::INFINITY).size().x
    }

    /// Draws the line, `width` wide, and higher where its words need several lines then.
    fn show(&self, ui: &mut Ui, width: f32) -> Response {
        let kit = theme(ui);
        let metrics = *kit.metrics();
        let side = ui.text_style_height(&TextStyle::Body);
        let text = self.words(ui, width - self.beside_the_words(ui));
        let lines = if text.rows.len() > 1 {
            text.size().y
        } else {
            side
        };
        let height = metrics.min_interactive.max(lines + 2.0 * metrics.gap_xs);
        let sense = if self.enabled {
            Sense::click()
        } else {
            Sense::hover()
        };
        let (rect, response) = ui.allocate_exact_size(vec2(width, height), sense);
        response.widget_info(|| match self.chosen {
            Some(chosen) => {
                WidgetInfo::selected(egui::Role::Button, self.enabled, chosen, &self.text)
            }
            None => WidgetInfo::labeled(egui::Role::Button, self.enabled, &self.text),
        });
        let hint = (!self.hint.is_empty()).then_some(self.hint.as_str());
        a11y::name(ui.ctx(), response.id, &self.text, hint);
        focus::draws_own_focus(ui.ctx(), response.id);
        let painter = ui.painter();
        let corner = kit.corner(metrics.radius_s);
        let in_force = self.chosen == Some(true);
        if in_force {
            painter.rect_filled(rect, corner, kit.color(Role::SelectionBg));
        } else if self.enabled && (response.hovered() || response.has_focus()) {
            painter.rect_filled(rect, corner, kit.color(Role::HoverBg));
        }
        let ink = if !self.enabled {
            kit.color(Role::TextDisabled)
        } else if in_force {
            kit.color(Role::Accent)
        } else {
            kit.color(Role::Text)
        };
        let middle = rect.center().y;
        let left = rect.left() + metrics.gap_s;
        let picture = Rect::from_center_size(pos2(left + side / 2.0, middle), vec2(side, side));
        paint_icon(painter, self.icon, picture, Stroke::new(1.6, ink));
        let key = self.key_line(ui);
        let words = pos2(left + side + metrics.gap_s, middle - text.size().y / 2.0);
        painter.galley(words, text, ink);
        let right = rect.right() - metrics.gap_s;
        let at = pos2(right - key.size().x, middle - key.size().y / 2.0);
        painter.galley(at, key, ink);
        if response.has_focus() {
            focus::paint_ring(painter, &kit, rect);
        }
        match hint {
            Some(hint) => response.on_hover_text(hint),
            None => response,
        }
    }
}

/// How wide a menu of `rows` is: as its widest line, and never wider than the window leaves.
pub fn menu_width(ui: &Ui, rows: &[MenuRow]) -> f32 {
    let widest = rows.iter().map(|row| row.width(ui)).fold(0.0, f32::max);
    let edges = Frame::popup(ui.style()).total_margin().sum().x;
    let gaps = 2.0 * theme(ui).metrics().gap_xs;
    let room = ui.ctx().content_rect().width() - edges - gaps;
    widest.min(room.max(1.0))
}

/// Draws `rows` in an open menu. The one that is chosen closes it, and its place is given.
pub fn menu_ui(ui: &mut Ui, rows: &[MenuRow]) -> Option<usize> {
    let width = menu_width(ui, rows);
    let mut chosen = None;
    for (index, row) in rows.iter().enumerate() {
        if row.apart {
            ui.separator();
        }
        if row.show(ui, width).clicked() {
            chosen = Some(index);
            ui.close();
        }
    }
    chosen
}

/// One step of a checklist: a circle (ticked when `done`) and the text.
pub fn check_step(ui: &mut Ui, number: usize, text: &str, done: bool) {
    let kit = theme(ui);
    let metrics = *kit.metrics();
    let size = kit.fonts().body * 1.25;
    ui.horizontal(|ui| {
        let (rect, response) = ui.allocate_exact_size(vec2(size, size), Sense::hover());
        response.widget_info(|| WidgetInfo::selected(egui::Role::CheckBox, true, done, text));
        a11y::name(ui.ctx(), response.id, text, None);
        let painter = ui.painter();
        let center = rect.center();
        let radius = size / 2.0;
        if done {
            painter.circle_filled(center, radius, kit.color(Sign::Done.role()));
            let ink = Stroke::new(2.0, kit.color(Role::TextOnAccent));
            painter.line(
                vec![
                    center + vec2(-radius * 0.45, 0.0),
                    center + vec2(-radius * 0.1, radius * 0.35),
                    center + vec2(radius * 0.45, -radius * 0.35),
                ],
                ink,
            );
        } else {
            painter.circle_stroke(
                center,
                radius - 1.0,
                Stroke::new(1.5, kit.color(Role::BorderStrong)),
            );
            painter.text(
                center,
                Align2::CENTER_CENTER,
                number.to_string(),
                FontId::proportional(kit.fonts().small),
                kit.color(Role::TextMuted),
            );
        }
        let shown = RichText::new(text);
        let shown = if done {
            shown.color(kit.color(Role::TextMuted)).strikethrough()
        } else {
            shown
        };
        ui.add_space(metrics.gap_xs);
        ui.add(Label::new(shown).selectable(false).wrap());
    });
}

/// The tip on the canvas: a rounded box with the sign of a hint at the bottom left of `area`.
pub fn tip(ui: &mut Ui, area: Rect, text: &str) {
    let kit = theme(ui);
    let metrics = *kit.metrics();
    let width = (area.width() - 2.0 * metrics.gap_m - 210.0).clamp(160.0, 560.0);
    // As high as its text needs at this width, laid out from its top: a text of several lines
    // grows down from its first line, so the card is placed by its height, not by its
    // bottom. A canvas too small for it shows no tip.
    let margin = kit.margin_xy(metrics.gap_s, metrics.gap_xs);
    // A sign is a square one line of body text high.
    let mark = ui.text_style_height(&TextStyle::Body);
    let room = width - margin.sum().x - mark - ui.spacing().item_spacing.x - 2.0;
    let lines = WidgetText::from(safe(text)).into_galley(
        ui,
        Some(TextWrapMode::Wrap),
        room,
        TextStyle::Body,
    );
    let height = lines.size().y.max(ui.spacing().interact_size.y) + margin.sum().y + 2.0;
    if width > area.width() - 2.0 * metrics.gap_m || height > area.height() - 2.0 * metrics.gap_m {
        return;
    }
    let rect = Rect::from_min_size(
        area.left_bottom() + vec2(metrics.gap_m, -metrics.gap_m - height),
        vec2(width, height),
    );
    ui.scope_builder(egui::UiBuilder::new().max_rect(rect), |ui| {
        ui.with_layout(Layout::top_down(Align::Min), |ui| {
            Frame::new()
                .fill(kit.color(Role::RaisedBg))
                .stroke(Stroke::new(metrics.hairline, kit.color(Role::Border)))
                .corner_radius(kit.corner(metrics.radius_m))
                .inner_margin(kit.margin_xy(metrics.gap_s, metrics.gap_xs))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        sign(ui, Sign::Hint);
                        ui.add(Label::new(safe(text)).wrap());
                    });
                });
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use easylabs_egui_kit::display::is_hidden_or_control;
    use easylabs_egui_kit::testing::harness_with_theme;
    use easylabs_theme::{Scale, ThemeKind};
    use egui_kittest::kittest::NodeT as _;

    const HOSTILE: &str = "Safe\u{202E}txt.exe\u{200B}\nline\u{2066}\u{FEFF}\u{E0041}\t\u{1B}[31m";
    const HOSTILE_NAME: &str = "Safe\u{202E}name\u{200B}\n\u{1B}[31m";

    #[test]
    fn a_parameter_row_hands_its_texts_over_without_hidden_characters() {
        let mut harness = harness_with_theme(
            ThemeKind::Dark,
            Scale::default(),
            [480.0, 900.0],
            String::from("1"),
            |ui, text| {
                for kind in [ParamKind::Bool, ParamKind::Int, ParamKind::Float] {
                    ui.push_id(format!("{kind:?}"), |ui| {
                        param_row(
                            ui,
                            text,
                            &ParamRow {
                                name: HOSTILE_NAME,
                                show_name: true,
                                title: HOSTILE,
                                summary: HOSTILE,
                                kind,
                                default: "1",
                                set: true,
                                refused: Some(HOSTILE),
                                less: "less",
                                more: "more",
                            },
                        );
                    });
                }
            },
        );
        harness.run_steps(2);
        let mut texts = Vec::new();
        for node in harness.root().children_recursive() {
            let node = node.accesskit_node();
            texts.extend(node.label());
            texts.extend(node.description().map(|text| text.to_string()));
            texts.extend(node.value());
        }
        let reached = texts.iter().filter(|text| text.contains("Safe")).count();
        assert!(reached >= 9, "every text reached the tree: {texts:?}");
        let hidden: Vec<&String> = texts
            .iter()
            .filter(|text| {
                text.chars()
                    .any(|c| is_hidden_or_control(c) && !matches!(c, '\u{200C}' | '\u{200D}'))
            })
            .collect();
        assert!(hidden.is_empty(), "{hidden:?}");
    }

    /// The title of a setting and its name in the file are whole in a pane of every width: they go
    /// on in the next line, or stand above the control.
    #[test]
    fn a_parameter_row_cuts_no_words() {
        const TITLE: &str = "Number of heads for keys and values";
        for width in [180.0, 220.0, 280.0, 340.0, 520.0] {
            let mut harness = harness_with_theme(
                ThemeKind::Dark,
                Scale::default(),
                [width, 900.0],
                String::from("1"),
                |ui, text| {
                    for kind in [ParamKind::Bool, ParamKind::Int, ParamKind::Float] {
                        ui.push_id(format!("{kind:?}"), |ui| {
                            let row = ParamRow {
                                name: "key_value_heads",
                                show_name: true,
                                title: TITLE,
                                summary: "",
                                kind,
                                default: "1",
                                set: true,
                                refused: None,
                                less: "less",
                                more: "more",
                            };
                            param_row(ui, text, &row);
                        });
                    }
                },
            );
            harness.run_steps(2);
            let mut titles = 0;
            for clipped in &harness.output().shapes {
                if let egui::Shape::Text(text) = &clipped.shape {
                    let words = text.galley.text();
                    assert!(!text.galley.elided, "{width}: {words} is cut");
                    titles += usize::from(words == TITLE);
                    let place = text.visual_bounding_rect();
                    assert!(
                        place.max.x <= width,
                        "{width}: {words} reaches {}",
                        place.max.x
                    );
                }
            }
            assert_eq!(titles, 3, "{width}: every row has its title");
        }
    }
}
