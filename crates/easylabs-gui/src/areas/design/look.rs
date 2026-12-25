//! Small pieces of drawing the panes of the area Design share: headings, chips, tags, cards,
//! the pictures of the tools, and the presentation of failures and problems.

use crate::UiTexts;
use easylabs_egui_kit::display::one_line;
use easylabs_egui_kit::{CardContent, Severity, Sign, a11y, page, theme};
use easylabs_graph_view::BlockTag;
use easylabs_i18n::{Language, Translator};
use easylabs_theme::Role;
use easylabs_workbench::{CoreFailure, Presentation, diagnostic_texts, present};
use egui::accesskit::Role as A11yRole;
use egui::{
    Align, Align2, Frame, Galley, Label, Layout, RichText, Sense, Stroke, StrokeKind, TextStyle,
    TextWrapMode, Ui, WidgetInfo, WidgetText, vec2,
};
use std::sync::Arc;

/// A name from outside (a graph file, a block of the project) as one safe line: control
/// characters become spaces, characters that hide or turn text around are dropped.
pub fn safe(text: &str) -> String {
    one_line(text).into_owned()
}

/// A heading of a pane section, as a heading for assistive technology.
pub fn heading(ui: &mut Ui, text: &str) {
    let size = theme(ui).fonts().heading;
    let shown = RichText::new(text).strong().size(size);
    a11y::heading(ui, Label::new(shown).wrap(), text, None);
}

/// A small, quiet caption above a group of rows: the name of a category, on several lines
/// where the pane is narrow, and on the right how many there are.
pub fn caption(ui: &mut Ui, text: &str, count: Option<usize>) {
    let color = theme(ui).color(Role::TextMuted);
    let small = |text: String| RichText::new(text).small().color(color);
    let laid_out = |ui: &Ui, text: RichText, width: f32| {
        WidgetText::from(text).into_galley(ui, Some(TextWrapMode::Wrap), width, TextStyle::Small)
    };
    let count = count.map(|count| small(count.to_string()));
    ui.horizontal(|ui| {
        // The number keeps its room on the right; the name wraps in what is left.
        let taken = count.clone().map_or(0.0, |count| {
            laid_out(ui, count, f32::INFINITY).size().x + ui.spacing().item_spacing.x
        });
        let left = (ui.available_width() - taken).max(0.0);
        let name = laid_out(ui, small(text.to_uppercase()).strong(), left);
        ui.add(Label::new(name).selectable(false));
        if let Some(count) = count {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.add(Label::new(count).selectable(false));
            });
        }
    });
}

/// The text of a tag.
pub fn tag_key(tag: BlockTag) -> &'static str {
    match tag {
        BlockTag::Rust => "design.tag.rust",
        BlockTag::Formula => "design.tag.formula",
        BlockTag::Script => "design.tag.script",
    }
}

/// What a tag says, as a word inside a sentence.
pub fn source_key(tag: BlockTag) -> &'static str {
    match tag {
        BlockTag::Rust => "design.inspector.source_native_note",
        BlockTag::Formula => "design.inspector.source_formula_note",
        BlockTag::Script => "design.inspector.source_script_note",
    }
}

/// The height of a tag: one line of body text and a thin edge, lower than the row it stands
/// in.
fn tag_height(ui: &Ui) -> f32 {
    ui.text_style_height(&TextStyle::Body) + 2.0 * theme(ui).metrics().hairline
}

/// `text` laid out on one line, however long, in the letters of `style` unless it brings its
/// own.
pub fn one_row(ui: &Ui, text: impl Into<WidgetText>, style: TextStyle) -> Arc<Galley> {
    let text: WidgetText = text.into();
    text.into_galley(ui, Some(TextWrapMode::Extend), f32::INFINITY, style)
}

/// The text of a tag, in the letters the tags on the canvas have.
fn tag_line(ui: &Ui, text: &str) -> Arc<Galley> {
    let kit = theme(ui);
    let text = RichText::new(text.to_uppercase())
        .monospace()
        .size(kit.fonts().small)
        .color(kit.color(Role::TextMuted));
    one_row(ui, text, TextStyle::Monospace)
}

/// How wide [`tag`] draws `text`.
pub fn tag_width(ui: &Ui, text: &str) -> f32 {
    let metrics = *theme(ui).metrics();
    tag_line(ui, text).size().x + 2.0 * (metrics.gap_xs + metrics.hairline)
}

/// A tag in a thin frame: BUILT IN, FORMULA, SCRIPT.
pub fn tag(ui: &mut Ui, text: &str) {
    let kit = theme(ui);
    let metrics = *kit.metrics();
    let line = tag_line(ui, text);
    let size = vec2(tag_width(ui, text), tag_height(ui));
    let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
    response.widget_info(|| WidgetInfo::labeled(A11yRole::Label, true, line.text()));
    ui.painter().rect_stroke(
        rect,
        kit.corner(metrics.radius_s),
        Stroke::new(metrics.hairline, kit.color(Role::BorderStrong)),
        StrokeKind::Inside,
    );
    let at = Align2::CENTER_CENTER.align_size_within_rect(line.size(), rect);
    ui.painter()
        .galley(at.min, line, kit.color(Role::TextMuted));
}

/// What a chip shows: a state, said by a sign of the kit and its colour, or a plain mark
/// in the colour of a role.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    /// A state: the sign stands before the text, so that it never rests on colour alone.
    State(Sign),
    /// A mark that is no state, such as a kind or a recommendation.
    Plain(Role),
}

impl From<Sign> for Tone {
    fn from(sign: Sign) -> Self {
        Self::State(sign)
    }
}

impl From<Role> for Tone {
    fn from(role: Role) -> Self {
        Self::Plain(role)
    }
}

impl Tone {
    /// The sign of a state; none for a plain mark.
    fn sign(self) -> Option<Sign> {
        match self {
            Self::State(sign) => Some(sign),
            Self::Plain(_) => None,
        }
    }

    /// The colour of the words.
    fn role(self) -> Role {
        match self {
            Self::State(sign) => sign.role(),
            Self::Plain(role) => role,
        }
    }
}

/// A chip: a short label on a quiet ground in the colour of `tone`, a state with its sign.
pub fn chip(ui: &mut Ui, text: &str, tone: impl Into<Tone>) {
    let tone = tone.into();
    page::chip(ui, tone.sign(), text, tone.role());
}

/// How wide [`chip`] draws `text` where it has room for one line.
pub fn chip_width(ui: &Ui, text: &str, tone: Tone) -> f32 {
    page::chip_width(ui, tone.sign(), text)
}

/// A card: a raised surface with a quiet edge, filling the width.
pub fn card<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    let kit = theme(ui);
    let metrics = *kit.metrics();
    Frame::new()
        .fill(kit.color(Role::RaisedBg))
        .stroke(Stroke::new(metrics.hairline, kit.color(Role::Border)))
        .corner_radius(kit.corner(metrics.radius_m))
        .inner_margin(kit.margin_xy(metrics.gap_m, metrics.gap_s))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add(ui)
        })
        .inner
}

/// A quiet line of text that wraps.
pub fn quiet(ui: &mut Ui, text: &str) {
    let color = theme(ui).color(Role::TextMuted);
    ui.add(Label::new(RichText::new(text).color(color)).wrap());
}

/// The translator of the texts of failures and problems in `language`.
fn diagnostic_translator(language: Language) -> Option<Translator<'static>> {
    diagnostic_texts()
        .ok()
        .map(|texts| texts.translator(language))
}

/// A presentation rendered in `language`: what, why, fix and the labels of its actions.
pub struct Rendered {
    /// What happened.
    pub what: String,
    /// Why.
    pub why: String,
    /// What to do.
    pub fix: String,
    /// The labels of the actions.
    pub actions: Vec<String>,
}

/// `presentation` in `language`. Values from outside are written as one safe line.
pub fn render(presentation: &Presentation, language: Language) -> Rendered {
    let Some(translator) = diagnostic_translator(language) else {
        return Rendered {
            what: presentation.code.clone(),
            why: String::new(),
            fix: String::new(),
            actions: Vec::new(),
        };
    };
    Rendered {
        what: safe(&presentation.what.render(&translator)),
        why: safe(&presentation.why.render(&translator)),
        fix: safe(&presentation.fix.render(&translator)),
        actions: presentation
            .actions
            .iter()
            .map(|action| safe(&action.label().render(&translator)))
            .collect(),
    }
}

/// A card for `failure` of the core or of the store, with `title`, and the actions
/// `actions` (already translated).
pub fn failure_card(
    texts: &UiTexts,
    severity: Severity,
    title: String,
    failure: &CoreFailure,
    actions: Vec<String>,
) -> CardContent {
    let shown = render(&present(failure), texts.language());
    CardContent {
        severity,
        title,
        what: shown.what,
        why: shown.why,
        fix: shown.fix,
        code: failure.code.clone(),
        technical: safe(&failure.message),
        actions,
    }
}

/// The pictures of the buttons of the toolbar, drawn as lines.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Icon {
    /// One that other parts of the window use as well.
    Kit(easylabs_egui_kit::Icon),
    /// A bent arrow to the left.
    Undo,
    /// A bent arrow to the right.
    Redo,
    /// Four corners.
    Fit,
    /// An arrow to the right.
    FlowAcross,
    /// An arrow downwards.
    FlowDown,
    /// Two boxes inside a frame.
    Group,
    /// Three boxes in a row, joined.
    Arrange,
}

/// The side of an [`icon_button`].
pub fn icon_side(ui: &Ui) -> f32 {
    let least = theme(ui).metrics().min_interactive;
    ui.spacing().interact_size.y.max(least)
}

/// A square button showing `icon`, named `name` for assistive technology and in its tip,
/// with `hint` as the longer description. `selected` marks the chosen one of a group.
pub fn icon_button(
    ui: &mut Ui,
    icon: Icon,
    enabled: bool,
    selected: bool,
    name: &str,
    hint: Option<&str>,
) -> egui::Response {
    let kit = theme(ui);
    let metrics = *kit.metrics();
    let side = icon_side(ui);
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, response) = ui.allocate_exact_size(vec2(side, side), sense);
    response
        .widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, enabled, selected, name));
    a11y::name(ui.ctx(), response.id, name, hint);
    easylabs_egui_kit::focus::draws_own_focus(ui.ctx(), response.id);
    let painter = ui.painter();
    let corner = kit.corner(metrics.radius_s);
    if selected {
        painter.rect_filled(rect, corner, kit.color(Role::SelectionBg));
    } else if enabled && (response.hovered() || response.has_focus()) {
        painter.rect_filled(rect, corner, kit.color(Role::HoverBg));
    }
    let ink = if !enabled {
        kit.color(Role::TextDisabled)
    } else if selected {
        kit.color(Role::Accent)
    } else {
        kit.color(Role::Text)
    };
    paint_icon(
        painter,
        icon,
        rect.shrink(side * 0.22),
        Stroke::new(1.6, ink),
    );
    if response.has_focus() {
        easylabs_egui_kit::focus::paint_ring(painter, &kit, rect);
    }
    let tip = match hint {
        Some(hint) => format!("{name}\n{hint}"),
        None => name.to_owned(),
    };
    response.on_hover_text(tip)
}

/// Draws `icon` into `rect` (a square) with `stroke`; the shapes follow a grid of 24.
pub fn paint_icon(painter: &egui::Painter, icon: Icon, rect: egui::Rect, stroke: Stroke) {
    let at = |x: f32, y: f32| rect.min + vec2(x / 24.0 * rect.width(), y / 24.0 * rect.height());
    let line = |points: Vec<egui::Pos2>| {
        painter.add(egui::Shape::line(points, stroke));
    };
    let bent = |mirror: bool| {
        let x = |value: f32| if mirror { 24.0 - value } else { value };
        line(vec![at(x(9.0), 14.0), at(x(4.0), 9.0), at(x(9.0), 4.0)]);
        let mut path = vec![at(x(4.0), 9.0), at(x(14.5), 9.0)];
        for step in 1..=12 {
            let angle = -std::f32::consts::FRAC_PI_2 + std::f32::consts::PI * step as f32 / 12.0;
            path.push(at(x(14.5 + 5.5 * angle.cos()), 14.5 + 5.5 * angle.sin()));
        }
        path.push(at(x(11.0), 20.0));
        line(path);
    };
    match icon {
        Icon::Kit(shared) => {
            painter.extend(shared.shapes(rect, stroke));
        }
        Icon::Undo => bent(false),
        Icon::Redo => bent(true),
        Icon::Fit => {
            for (x, y, dx, dy) in [
                (3.0, 3.0, 1.0, 1.0),
                (21.0, 3.0, -1.0, 1.0),
                (3.0, 21.0, 1.0, -1.0),
                (21.0, 21.0, -1.0, -1.0),
            ] {
                line(vec![at(x, y + 6.0 * dy), at(x, y), at(x + 6.0 * dx, y)]);
            }
        }
        Icon::FlowAcross => {
            line(vec![at(3.0, 12.0), at(21.0, 12.0)]);
            line(vec![at(15.0, 6.0), at(21.0, 12.0), at(15.0, 18.0)]);
        }
        Icon::FlowDown => {
            line(vec![at(12.0, 3.0), at(12.0, 21.0)]);
            line(vec![at(6.0, 15.0), at(12.0, 21.0), at(18.0, 15.0)]);
        }
        Icon::Arrange => {
            for x in [2.0, 9.5, 17.0] {
                let inner = egui::Rect::from_min_max(at(x, 8.0), at(x + 5.0, 16.0));
                painter.rect_stroke(inner, 1.0, stroke, egui::StrokeKind::Middle);
            }
            line(vec![at(7.0, 12.0), at(9.5, 12.0)]);
            line(vec![at(14.5, 12.0), at(17.0, 12.0)]);
        }
        Icon::Group => {
            let frame = egui::Rect::from_min_max(at(2.0, 4.0), at(22.0, 20.0));
            painter.rect_stroke(frame, 2.0, stroke, egui::StrokeKind::Middle);
            for x in [6.0, 13.0] {
                let inner = egui::Rect::from_min_max(at(x, 9.0), at(x + 5.0, 15.0));
                painter.rect_stroke(inner, 1.0, stroke, egui::StrokeKind::Middle);
            }
        }
    }
}
