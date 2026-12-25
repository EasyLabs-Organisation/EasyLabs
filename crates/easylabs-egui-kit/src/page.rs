//! The parts a page of an area is built from, so that every area reads the same way: a
//! title with one sentence that says what the page is for ([`page_header`]), sections with
//! a heading on a raised card ([`section`]), a clearly named fold for what only some people
//! need ([`fold`]), a small filled state ([`chip`]), a name with its value ([`fact`],
//! [`fact_row`]), and a line that stays on one line and shows all of itself on hover
//! ([`elided`]).
//!
//! Every length and colour comes from the [`KitTheme`](crate::KitTheme) in force; each part
//! is named for assistive technology.

use crate::theme::proportions::{CHIP_PAD_SHARE, READING_WIDTH_LINES};
use crate::{KitTheme, Sign, a11y, theme};
use easylabs_theme::Role;
use egui::accesskit::Role as A11yRole;
use egui::{
    Align, AsIdSalt, CollapsingHeader, FontFamily, Frame, Id, Label, Layout, Rect, Response,
    RichText, Sense, TextStyle, TextWrapMode, Ui, UiBuilder, Vec2, WidgetText,
};

/// The title of a page and one sentence that says what the page is for, in a column no wider
/// than a line that reads well. The title is a heading for assistive technology; the sentence
/// describes it.
pub fn page_header(ui: &mut Ui, title: &str, intro: &str) {
    let kit = theme(ui);
    let metrics = *kit.metrics();
    let description = (!intro.is_empty()).then_some(intro);
    let shown = RichText::new(title).text_style(TextStyle::Name(crate::TITLE_STYLE.into()));
    a11y::heading(ui, Label::new(shown).wrap(), title, description);
    if !intro.is_empty() {
        ui.add_space(metrics.gap_xs);
        ui.scope(|ui| {
            let line = ui.text_style_height(&TextStyle::Body);
            ui.set_max_width(ui.available_width().min(line * READING_WIDTH_LINES));
            ui.add(Label::new(RichText::new(intro).color(kit.color(Role::TextMuted))).wrap());
        });
    }
    ui.add_space(metrics.gap_m);
}

/// A section of a page: a raised card the full width of `ui` with `title` as its heading,
/// an optional line of `hint` below it, then what `add` draws. For assistive technology it
/// is one group named `title`, with the heading inside it. A gap follows the card.
pub fn section<R>(
    ui: &mut Ui,
    id_salt: impl AsIdSalt,
    title: &str,
    hint: Option<&str>,
    add: impl FnOnce(&mut Ui) -> R,
) -> R {
    let kit = theme(ui);
    let metrics = *kit.metrics();
    let inner = ui
        .push_id(id_salt, |ui| {
            a11y::named_scope(ui, A11yRole::Group, title, hint, |ui| {
                Frame::new()
                    .fill(kit.color(Role::RaisedBg))
                    .stroke(kit.card_edge())
                    .corner_radius(kit.corner(metrics.radius_m))
                    .inner_margin(kit.margin(metrics.gap_m))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        heading(ui, title);
                        if let Some(hint) = hint.filter(|hint| !hint.is_empty()) {
                            ui.add(
                                Label::new(RichText::new(hint).color(kit.color(Role::TextMuted)))
                                    .wrap(),
                            );
                        }
                        ui.add_space(metrics.gap_s);
                        add(ui)
                    })
                    .inner
            })
            .inner
        })
        .inner;
    ui.add_space(metrics.gap_m);
    inner
}

/// A heading inside a section or a pane: strong text, a heading for assistive technology.
pub fn heading(ui: &mut Ui, text: &str) {
    let shown = RichText::new(text).heading();
    a11y::heading(ui, Label::new(shown).wrap(), text, None);
}

/// A smaller heading for a part of a section, in the letters of a heading and the size of text;
/// a heading for assistive technology.
pub fn subheading(ui: &mut Ui, text: &str) {
    let shown = emphasized(ui, text);
    a11y::heading(ui, Label::new(shown).wrap(), text, None);
}

/// The [`heading`] of details that can take the place of the list they were chosen in. Whoever
/// opened them with a key goes on here: `id` has the keyboard focus then, a screen reader reads
/// on from the title, and the next key does not press anything yet.
pub fn details_title(ui: &mut Ui, id: Id, text: &str) {
    if !ui.memory(|memory| memory.has_focus(id)) {
        heading(ui, text);
        return;
    }
    let shown = Label::new(RichText::new(text).heading()).wrap();
    let place = ui.add(shown).rect;
    ui.interact(place, id, Sense::focusable_noninteractive());
    ui.ctx().accesskit_node_builder(id, |node| {
        node.set_role(A11yRole::Heading);
        node.set_label(text);
    });
}

/// The letters of headings, for a title in another size.
pub(crate) fn heading_letters(ui: &Ui) -> FontFamily {
    TextStyle::Heading.resolve(ui.style()).family
}

/// `text` in the letters of a heading, in the size of the text around it. [`RichText::strong`]
/// alone changes only the colour.
fn emphasized(ui: &Ui, text: &str) -> RichText {
    RichText::new(text).family(heading_letters(ui)).strong()
}

/// A quiet line of explanation, wrapped.
pub fn hint(ui: &mut Ui, text: &str) {
    let color = theme(ui).color(Role::TextMuted);
    ui.add(Label::new(RichText::new(text).color(color)).wrap());
}

/// A fold that hides what only some people need behind a header named `title` (for
/// example "Advanced: …"), so that nothing is taken away, only put aside. It starts open
/// when `open` is set; afterwards it keeps what the person chose. The header is a button
/// named `title`, reached with Tab and toggled with Space or Enter; a long title takes
/// several lines. Returns what `add` drew, if the fold is open.
pub fn fold<R>(
    ui: &mut Ui,
    id_salt: impl AsIdSalt,
    title: &str,
    open: bool,
    add: impl FnOnce(&mut Ui) -> R,
) -> Option<R> {
    let shown = fold_header(ui, emphasized(ui, title))
        .id_salt(id_salt)
        .default_open(open)
        .show(ui, add);
    a11y::name(ui.ctx(), shown.header_response.id, title, None);
    shown.body_returned
}

/// The header of a fold with its `title`, for a fold that is to look other than [`fold`]
/// draws it. The title takes as many lines as the width of `ui` asks for. egui alone keeps
/// it on one line, however long, and widens everything around it past the edge of the pane.
pub fn fold_header(ui: &Ui, title: impl Into<WidgetText>) -> CollapsingHeader {
    let spacing = ui.spacing();
    let width = ui.available_width() - spacing.indent - spacing.button_padding.x;
    let title = title.into().into_galley(
        ui,
        Some(TextWrapMode::Wrap),
        width.max(0.0),
        TextStyle::Button,
    );
    CollapsingHeader::new(title)
}

/// A small filled state, as [`badge`](crate::badge()) with a sign: `text` in the colour of
/// `role`, after `sign` when given, on a soft ground of the same colour. The text says the
/// state, so it never rests on colour. In a row it stays on one line and no higher than that
/// needs, however high the row is; in a column narrower than the text it goes on below.
pub fn chip(ui: &mut Ui, sign: Option<Sign>, text: &str, role: Role) -> Response {
    let kit = theme(ui);
    let ground = chip_ground(&kit, role);
    let margin = ground.total_margin();
    let mark = chip_mark(ui, &kit, sign);
    let left = (ui.available_width() - margin.sum().x - mark).max(0.0);
    let words = WidgetText::from(RichText::new(text).small().color(kit.color(role)));
    let words = words.into_galley(ui, None, left, TextStyle::Small);
    // As high as a sign also without one, so that several states stand equally high.
    let height = ui.text_style_height(&TextStyle::Body).max(words.size().y);
    let content = Vec2::new(mark + words.size().x, height);
    // A frame that lays out its own content would grow as high as the row it stands in.
    let (rect, response) = ui.allocate_exact_size(content + margin.sum(), Sense::hover());
    let inside = rect - margin;
    ui.painter().add(ground.paint(inside));
    let row = Layout::left_to_right(Align::Center);
    let mut row = ui.new_child(UiBuilder::new().max_rect(inside).layout(row));
    row.spacing_mut().item_spacing.x = kit.metrics().gap_xs;
    if let Some(sign) = sign {
        crate::sign::paint_sign(&mut row, &kit, role, sign);
    }
    row.add(Label::new(words).selectable(false));
    response
}

/// How wide [`chip`] draws `text` where it has room for one line.
pub fn chip_width(ui: &Ui, sign: Option<Sign>, text: &str) -> f32 {
    let kit = theme(ui);
    let words = WidgetText::from(RichText::new(text).small());
    let extend = Some(TextWrapMode::Extend);
    let words = words.into_galley(ui, extend, f32::INFINITY, TextStyle::Small);
    // The ground is as wide in every colour.
    let margin = chip_ground(&kit, Role::Text).total_margin();
    margin.sum().x + chip_mark(ui, &kit, sign) + words.size().x
}

/// The ground of a [`chip`] in the colour of `role`.
fn chip_ground(kit: &KitTheme, role: Role) -> Frame {
    let metrics = kit.metrics();
    Frame::new()
        .fill(kit.soft_ground(role))
        .stroke(kit.soft_edge(role))
        .corner_radius(kit.corner(metrics.radius_l))
        .inner_margin(kit.margin_xy(metrics.gap_s, metrics.gap_xs * CHIP_PAD_SHARE))
}

/// The room `sign` takes before the text of a [`chip`], with the gap between the two.
fn chip_mark(ui: &Ui, kit: &KitTheme, sign: Option<Sign>) -> f32 {
    // A sign is a square one line of body text high.
    let side = ui.text_style_height(&TextStyle::Body);
    sign.map_or(0.0, |_| side + kit.metrics().gap_xs)
}

/// A name and its value on one line that wraps where it must: the name quiet, the value in
/// the text colour (in the monospace font when `code` is set). For assistive technology the
/// pair is one group named "name: value".
pub fn fact(ui: &mut Ui, name: &str, value: &str, code: bool) {
    let kit = theme(ui);
    let label = format!("{name}: {value}");
    a11y::named_scope(ui, A11yRole::Group, &label, None, |ui| {
        text_row(ui, |ui| {
            ui.add(
                Label::new(RichText::new(format!("{name}:")).color(kit.color(Role::TextMuted)))
                    .selectable(false),
            );
            let value = if code {
                RichText::new(value).monospace()
            } else {
                RichText::new(value)
            };
            ui.add(Label::new(value).wrap());
        });
    });
}

/// The width of the name column of [`fact_row`]s with these `names`: the widest of them,
/// but never more than two fifths of the room, so that the values keep the rest.
pub fn fact_width(ui: &Ui, names: &[&str]) -> f32 {
    let widest = names
        .iter()
        .map(|name| {
            egui::WidgetText::from(*name)
                .into_galley(
                    ui,
                    Some(egui::TextWrapMode::Extend),
                    f32::INFINITY,
                    TextStyle::Body,
                )
                .size()
                .x
        })
        .fold(0.0, f32::max);
    widest
        .min(ui.available_width() * crate::theme::proportions::FACT_NAME_SHARE)
        .max(0.0)
}

/// One row of a list of facts: `name` quiet in a column `name_width` wide (see
/// [`fact_width`]), then what `add` draws in the rest of the room. Where the room is too
/// narrow for two columns, the value goes below its name instead.
pub fn fact_row<R>(ui: &mut Ui, name_width: f32, name: &str, add: impl FnOnce(&mut Ui) -> R) -> R {
    let kit = theme(ui);
    let metrics = *kit.metrics();
    let muted = kit.color(Role::TextMuted);
    let name_label = |ui: &mut Ui| {
        ui.add(
            Label::new(RichText::new(name).color(muted))
                .wrap()
                .selectable(false),
        );
    };
    if ui.available_width() < name_width * crate::theme::proportions::FACT_TWO_COLUMNS {
        name_label(ui);
        return add(ui);
    }
    // Both columns start at the top of the row, so that a name stays beside the first
    // line of its value however tall the value grows.
    let row = Vec2::new(ui.available_width(), 0.0);
    ui.allocate_ui_with_layout(row, egui::Layout::left_to_right(egui::Align::Min), |ui| {
        ui.spacing_mut().item_spacing.x = metrics.gap_m;
        ui.allocate_ui_with_layout(
            Vec2::new(name_width, 0.0),
            egui::Layout::top_down(egui::Align::Min),
            |ui| {
                ui.set_width(name_width);
                name_label(ui);
            },
        );
        ui.vertical(add).inner
    })
    .inner
}

/// `text` on one line: cut with "…" where the room ends, the whole text shown on hover.
pub fn elided(ui: &mut Ui, text: impl Into<egui::WidgetText>) -> Response {
    ui.add(Label::new(text).truncate().show_tooltip_when_elided(true))
}

/// A row of texts and small signs that goes on in the next line when the room ends, as high as
/// its text. A [`button_row`] and [`Ui::horizontal_wrapped`] are as high as a button also when
/// there is none in them, which sets a row of text further apart than the lines around it.
pub fn text_row<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    let line = Vec2::new(
        ui.available_size_before_wrap().x,
        ui.text_style_height(&TextStyle::Body),
    );
    let layout = egui::Layout::left_to_right(egui::Align::Center).with_main_wrap(true);
    ui.allocate_ui_with_layout(line, layout, add).inner
}

/// A row of buttons and other controls that wraps onto the next line when the room ends,
/// with the gap of the theme between them.
pub fn button_row<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    let gap = theme(ui).metrics().gap_s;
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = Vec2::new(gap, gap);
        add(ui)
    })
    .inner
}

/// Begins the next row of a wrapping row, as high as a control from its start, so that a text and
/// the control after it stand on one middle line. A row that begins with [`Ui::end_row`] alone has
/// no height yet: a text at its start stands at its top.
pub fn next_row(ui: &mut Ui) {
    let height = ui.spacing().interact_size.y;
    ui.end_row();
    ui.set_row_height(height);
}

/// Offers what is drawn next in `ui` a room `height` high, however much of the height of `ui`
/// is taken already. For what stands below something that would push it out of a low
/// [`pane`](crate::pane()): the pane then scrolls the two of them.
pub fn offer_height(ui: &mut Ui, height: f32) {
    // Not with `Ui::set_max_height`: in a ui that holds something already, it goes back to the
    // top and lets what follows be drawn over it.
    let room = Rect::from_min_size(ui.cursor().min, Vec2::new(0.0, height));
    ui.expand_to_include_rect(room);
}

/// A strip at the bottom of a pane that stays in view while the rest scrolls, for the main
/// action of the pane. Call it before the scrolling part, which then takes the room left.
///
/// In a pane too low for both, the strip would leave the scrolling part next to nothing. It
/// then stands above that part, which is offered the whole height, and the pane scrolls the
/// two of them. So what follows the strip has to be a part that scrolls by itself and fills
/// the room it is offered, and both belong into a [`pane`](crate::pane()).
pub fn footer<R>(ui: &mut Ui, id_salt: impl AsIdSalt, add: impl FnOnce(&mut Ui) -> R) -> R {
    let kit = theme(ui);
    let metrics = *kit.metrics();
    let salt = egui::IdSalt::new(id_salt);
    let id = ui.make_persistent_id(salt);
    let margin = kit.margin_xy(metrics.gap_m, metrics.gap_s);
    let frame = Frame::new()
        .fill(kit.color(Role::PaneBg))
        .inner_margin(margin);
    let room = ui.available_height();
    let fits = |content: f32| {
        let rest = room - content - margin.sum().y;
        rest >= crate::theme::proportions::PINNED_LEAVES_CONTROLS * metrics.min_interactive
    };
    // As high as what the strip holds was drawn last. It is equally wide in both places, so
    // its height does not depend on where it stands, and the strip does not go back and forth.
    let height_id = id.with("height");
    let before: Option<f32> = ui.data(|data| data.get_temp(height_id));
    let pinned = fits(before.unwrap_or(metrics.min_interactive));
    let content = egui::UiBuilder::new()
        // The same ids in both places: a button keeps the keyboard focus when the strip moves.
        .scope_id(id.with("content"))
        .layout(egui::Layout::top_down(egui::Align::Min));
    let shown = if pinned {
        crate::fit::bottom_strip(ui, salt, frame, |ui| ui.scope_builder(content, add))
    } else {
        let shown = frame.show(ui, |ui| ui.scope_builder(content, add)).inner;
        ui.separator();
        offer_height(ui, room);
        shown
    };
    let height = shown.response.rect.height();
    ui.data_mut(|data| data.insert_temp(height_id, height));
    if fits(height) != pinned {
        crate::fit::settle(ui.ctx(), "the strip with the main action found its place");
    }
    shown.inner
}
