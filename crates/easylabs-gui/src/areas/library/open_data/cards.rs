//! The cards of "Models & data", one below the other in the list pane, in three groups:
//! models, datasets a run can learn from, and, closed at the end, datasets that can only be
//! looked at. A card says in a few words what its entry is and, once something of it is on this
//! computer, in which state, and leads to its details.

use super::{
    Action, KindFilter, Models, StateFilter, detail::title_id, kind_name, of_kind, only_to_look_at,
    size_text, state_word, tells_state,
};
use crate::areas::design::{self, Tone, chip_width};
use crate::areas::library::{shown::visible, widgets, words::Words};
use crate::shell::{button_height, button_width};
use easylabs_components::{LibraryRow, LibraryState};
use easylabs_egui_kit::page::fold_header;
use easylabs_egui_kit::{ActionButton, ViewState, a11y, focus, progress_row, state_view, theme};
use easylabs_theme::Role;
use egui::{
    Align, Frame, Id, Label, Layout, Response, RichText, Sense, Shape, Stroke, StrokeKind, Ui,
    UiBuilder, accesskit::Role as A11yRole, epaint::RectShape, vec2,
};

/// The id of the card of the entry `id`, the same in every frame, so that the way back from the
/// details can hand it the keyboard focus before it is drawn.
pub(crate) fn card_id(id: &str) -> Id {
    Id::unique(("easylabs.models.card", id))
}

/// Draws the cards of the entries the filters let through. The one that is pressed is chosen,
/// and its details come to the front.
pub(crate) fn show(ui: &mut Ui, models: &mut Models, words: &Words<'_>, actions: &mut Vec<Action>) {
    let metrics = *theme(ui).metrics();
    let shown: Vec<LibraryRow> = models.shown_rows().into_iter().cloned().collect();
    if shown.is_empty() {
        ui.add_space(metrics.gap_l);
        let response = state_view(
            ui,
            ViewState::Empty {
                title: &words.t("models.empty_title"),
                hint: &words.t("models.empty_hint"),
                action: Some(&words.t("models.empty_clear")),
            },
        );
        if response.action {
            models.view.query.clear();
            models.view.kind = KindFilter::All;
            models.view.state = StateFilter::All;
        }
        return;
    }
    let (to_look, to_use): (Vec<&LibraryRow>, Vec<&LibraryRow>) =
        shown.iter().partition(|row| only_to_look_at(row));
    let (for_models, to_train): (Vec<&LibraryRow>, Vec<&LibraryRow>) = to_use
        .iter()
        .copied()
        .partition(|row| of_kind(KindFilter::Models, row));
    let mut chosen = None;
    for (key, rows) in [
        ("models.group_models", for_models),
        ("models.group_train", to_train),
    ] {
        if rows.is_empty() {
            continue;
        }
        ui.add_space(metrics.gap_s);
        widgets::subheading(ui, &words.f(key, &[("count", &rows.len().to_string())]));
        chosen = cards(ui, models, &rows, words, actions).or(chosen);
    }
    if models.has_kind(KindFilter::Datasets) && !models.has_kind(KindFilter::Models) {
        widgets::quiet(ui, &words.t("models.no_models"));
    }
    if !to_look.is_empty() {
        // What was searched for is not hidden, nor is the only thing there is.
        let open = to_use.is_empty() || models.view.narrows();
        chosen = looked_at(ui, models, &to_look, open, words, actions).or(chosen);
    }
    if let Some((id, pressed)) = chosen {
        if pressed.has_focus() {
            // Whoever works with the keyboard goes on where the details begin.
            ui.memory_mut(|memory| memory.request_focus(title_id(&id)));
        }
        models.select(id);
        actions.push(Action::ShowDetails);
    }
}

/// The cards of `rows`. Returns the entry whose card was pressed, and what was pressed of it.
fn cards(
    ui: &mut Ui,
    models: &Models,
    rows: &[&LibraryRow],
    words: &Words<'_>,
    actions: &mut Vec<Action>,
) -> Option<(String, Response)> {
    let mut chosen = None;
    for row in rows {
        if let Some(pressed) = card(ui, models, row, words, actions) {
            chosen = Some((row.entry.id.clone(), pressed));
        }
    }
    chosen
}

/// The cards of the datasets that can only be looked at, in a fold that is closed at first:
/// whoever wants to train needs none of them. With `open` they stand below a heading, as the
/// other cards do.
fn looked_at(
    ui: &mut Ui,
    models: &Models,
    rows: &[&LibraryRow],
    open: bool,
    words: &Words<'_>,
    actions: &mut Vec<Action>,
) -> Option<(String, Response)> {
    let title = words.f("models.group_look", &[("count", &rows.len().to_string())]);
    let mut inside = |ui: &mut Ui| {
        widgets::quiet(ui, &words.t("models.group_look_hint"));
        cards(ui, models, rows, words, actions)
    };
    ui.add_space(theme(ui).metrics().gap_s);
    if open {
        widgets::subheading(ui, &title);
        return inside(ui);
    }
    fold_header(ui, title)
        .id_salt("easylabs.models.looked_at")
        .show_unindented(ui, inside)
        .body_returned
        .flatten()
}

/// One card: what the entry is, its size and licence, its state and what to do next. Returns
/// what was pressed to see its details, the card itself or its button.
fn card(
    ui: &mut Ui,
    models: &Models,
    row: &LibraryRow,
    words: &Words<'_>,
    actions: &mut Vec<Action>,
) -> Option<Response> {
    let kit = theme(ui);
    let metrics = kit.metrics();
    let id = row.entry.id.as_str();
    let selected = models.view.selected.as_deref() == Some(id);
    let name = visible(&row.entry.name, false);
    let (state, tone) = state_word(models, words, row);
    // How high the card is shows only after its content, which stands on this ground.
    let ground = ui.painter().add(Shape::Noop);
    let builder = UiBuilder::new().scope_id(card_id(id)).sense(Sense::click());
    let scope = ui.scope_builder(builder, |ui| {
        // The whole card answers a click; a text that can be selected would take it.
        ui.style_mut().interaction.selectable_labels = false;
        Frame::new()
            .inner_margin(kit.margin(metrics.gap_m))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                let overline = words.f(
                    "models.overline",
                    &[
                        ("kind", &kind_name(words, row.entry.kind)),
                        ("publisher", &visible(&row.entry.publisher, false)),
                    ],
                );
                ui.add(Label::new(RichText::new(overline).small().weak()).wrap());
                let title = RichText::new(name.as_str())
                    .strong()
                    .size(kit.fonts().button + 2.0);
                ui.add(Label::new(title).wrap());
                let summary = row.entry.summary.get(words.language());
                ui.add(Label::new(RichText::new(visible(summary, false)).weak()).wrap());
                ui.add_space(metrics.gap_xs);
                let facts = words.f(
                    "models.facts",
                    &[
                        ("size", &size_text(words, row)),
                        ("license", &visible(&row.entry.license.spdx, false)),
                    ],
                );
                ui.add(Label::new(facts).wrap());
                if super::source_moved(row) {
                    widgets::marked(ui, &words.t("models.newer_at_source"), Role::Info);
                }
                ui.add_space(metrics.gap_xs);
                state_and_action(ui, models, row, words, &state, tone, actions)
            })
            .inner
    });
    let response = scope.response;
    ui.painter().set(ground, surface(ui, &response, selected));
    let ctx = ui.ctx();
    focus::round_ring(ctx, response.id, metrics.radius_m);
    let said = if tells_state(models, row) {
        words.f("models.card_name", &[("name", &name), ("state", &state)])
    } else {
        name
    };
    a11y::name(ctx, response.id, &said, None);
    a11y::set_bounds(ctx, response.id, response.rect);
    ctx.accesskit_node_builder(response.id, |node| {
        node.set_role(A11yRole::ListItem);
        node.set_selected(selected);
    });
    scope
        .inner
        .or_else(|| response.clicked().then_some(response))
}

/// The ground and the edge of `card`: in the accent colour if it is the chosen one, else soft
/// under the pointer. The edge lies inside, so that nothing moves when another card is chosen.
fn surface(ui: &Ui, card: &Response, selected: bool) -> RectShape {
    let kit = theme(ui);
    let metrics = kit.metrics();
    let raised = kit.color(Role::RaisedBg);
    let (fill, edge) = if selected {
        let edge = Stroke::new(metrics.strong_stroke, kit.color(Role::Accent));
        (raised.blend(kit.color(Role::SelectionBg)), edge)
    } else {
        let fill = if card.hovered() {
            kit.color(Role::HoverBg)
        } else {
            raised
        };
        let line = if kit.outlines() {
            Role::BorderStrong
        } else {
            Role::Border
        };
        (fill, Stroke::new(metrics.hairline, kit.color(line)))
    };
    let corner = kit.corner(metrics.radius_m);
    RectShape::new(card.rect, corner, fill, edge, StrokeKind::Inside)
}

/// The state of the card and its one button, beside each other where both of them fit, else the
/// button below the state. An entry of which nothing is here has the button alone, at the same
/// place. Returns the button if it was pressed. While the entry is loaded, the progress stands
/// there instead.
fn state_and_action(
    ui: &mut Ui,
    models: &Models,
    row: &LibraryRow,
    words: &Words<'_>,
    state: &str,
    tone: Tone,
    actions: &mut Vec<Action>,
) -> Option<Response> {
    let id = row.entry.id.as_str();
    if let Some(share) = models.share(id) {
        if progress_row(ui, state, Some(share), true) {
            actions.push(Action::Stop { id: id.to_owned() });
        }
        return None;
    }
    let label = action_text(words, row);
    let button = |ui: &mut Ui| action_button(ui, models, row, words, &label);
    let state = tells_state(models, row).then_some(state);
    let before = state.map_or(0.0, |state| {
        chip_width(ui, state, tone) + ui.spacing().item_spacing.x
    });
    let response = if before + button_width(ui, &label, false) <= ui.available_width() {
        // One control high: a right-to-left layout would otherwise take all the height.
        let line = vec2(ui.available_width(), button_height(ui));
        ui.allocate_ui_with_layout(line, Layout::left_to_right(Align::Center), |ui| {
            if let Some(state) = state {
                chip(ui, state, tone);
            }
            ui.with_layout(Layout::right_to_left(Align::Center), button)
                .inner
        })
        .inner
    } else {
        if let Some(state) = state {
            chip(ui, state, tone);
        }
        button(ui)
    };
    response.clicked().then_some(response)
}

/// What can be done next with the entry of `row`, as the button of its card says it.
fn action_text(words: &Words<'_>, row: &LibraryRow) -> String {
    words.t(match &row.state {
        LibraryState::NotReleased { .. } => "models.why_not",
        LibraryState::NotLoaded { partial_bytes } if *partial_bytes > 0 => "models.go_on_ellipsis",
        LibraryState::NotLoaded { .. } => "models.load_ellipsis",
        LibraryState::Damaged { .. } => "models.repair_ellipsis",
        LibraryState::UpdateAvailable { .. } => "models.update_ellipsis",
        LibraryState::Present { .. } | LibraryState::Loading { .. } => "models.details",
    })
}

/// The button of a card with `label` on it.
fn action_button(
    ui: &mut Ui,
    models: &Models,
    row: &LibraryRow,
    words: &Words<'_>,
    label: &str,
) -> Response {
    let id = row.entry.id.as_str();
    // One green button: beside the details it is theirs, else that of the chosen entry. What can
    // only be looked at has none.
    let main = models.view.in_tabs
        && row.can_load()
        && !only_to_look_at(row)
        && models.view.selected.as_deref() == Some(id);
    let button = ActionButton::new(label);
    let button = if main { button.primary() } else { button };
    let response = ui.add_enabled(!models.busy(id), button);
    let named = words.f(
        "models.action_for",
        &[
            ("action", label),
            ("name", &visible(&row.entry.name, false)),
        ],
    );
    a11y::name(ui.ctx(), response.id, &named, None);
    response
}

/// A small mark of the state, `text` in the colour of `tone`; a state with its sign.
pub(crate) fn chip(ui: &mut Ui, text: &str, tone: Tone) {
    a11y::named_scope(ui, A11yRole::Group, text, None, |ui| {
        design::chip(ui, text, tone);
    });
}
