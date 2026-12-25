//! The list pane of "Models & data": one sentence that says what the library is, search, the
//! kind and the state to show once the list is long, the cards, and in a fold which list it
//! is, the space the library takes and the look at the sources.

use super::{Action, KindFilter, Models, StateFilter, cards};
use crate::areas::design::Tone;
use crate::areas::library::{numbers, widgets, words::Words};
use easylabs_egui_kit::page::fold_header;
use easylabs_egui_kit::{
    Sign, ViewState, a11y, line_field, message_card, progress_row, state_view, theme,
};
use easylabs_theme::Role;
use egui::{Label, Ui};

/// A list of fewer entries is seen at a glance, so that nothing searches or filters it.
const FILTERED_FROM: usize = 7;

/// The short status in the header of the list pane.
pub(crate) fn status(models: &Models, words: &Words<'_>) -> String {
    if models.snapshot.is_none() || models.rows().len() < FILTERED_FROM {
        return String::new();
    }
    words.f(
        "list.count",
        &[
            ("shown", &models.shown_rows().len().to_string()),
            ("all", &models.rows().len().to_string()),
        ],
    )
}

/// Draws the part of the list pane below the choice of section.
pub(crate) fn show(ui: &mut Ui, models: &mut Models, words: &Words<'_>, actions: &mut Vec<Action>) {
    if models.snapshot.is_none() {
        not_read(ui, models, words, actions);
        return;
    }
    ui.add(Label::new(words.g("library.intro", &[])).wrap());
    if models.rows().len() >= FILTERED_FROM {
        filters(ui, models, words);
    }
    cards::show(ui, models, words, actions);
    ui.add_space(theme(ui).metrics().gap_s);
    fold_header(ui, words.t("models.more_side"))
        .id_salt("easylabs.models.more_side")
        .default_open(models.view.expert)
        .show(ui, |ui| {
            list_line(ui, models, words);
            space(ui, models, words);
            ui.separator();
            sources(ui, models, words, actions);
        });
}

/// What stands there until the library is read: that it is being read, or why it was not and the
/// way to try again.
fn not_read(ui: &mut Ui, models: &Models, words: &Words<'_>, actions: &mut Vec<Action>) {
    let Some(failure) = &models.open_failure else {
        state_view(
            ui,
            ViewState::Loading {
                label: &words.t("models.reading"),
                progress: None,
                cancel: false,
            },
        );
        return;
    };
    let card = failure.card(
        words,
        words.t("models.open_failed"),
        vec![words.t("action.retry")],
    );
    if message_card(ui, &card).is_some() {
        actions.push(Action::Reopen);
    }
}

/// Which list of entries this is.
fn list_line(ui: &mut Ui, models: &Models, words: &Words<'_>) {
    if let Some(snapshot) = &models.snapshot {
        widgets::quiet(
            ui,
            &words.n(
                "list_line",
                snapshot.view.rows.len() as u64,
                &[("revision", &snapshot.view.catalog_revision.to_string())],
            ),
        );
    }
}

/// Search, kind and state.
fn filters(ui: &mut Ui, models: &mut Models, words: &Words<'_>) {
    let field = ui.add(
        line_field(&mut models.view.query)
            .id_salt("easylabs.models.search")
            .hint_text(words.t("models_filter.search_hint"))
            .desired_width(f32::INFINITY),
    );
    a11y::name(
        ui.ctx(),
        field.id,
        &words.t("models_filter.search_name"),
        None,
    );
    // A list of one kind has none to choose, and one that can be loaded as a whole has nothing
    // that is not available: a filter that never finds anything is not offered.
    if models.has_kind(KindFilter::Models) && models.has_kind(KindFilter::Datasets) {
        widgets::subheading(ui, &words.t("models_filter.kind"));
        let kinds = [
            (KindFilter::All, words.t("models_filter.all_kinds")),
            (KindFilter::Models, words.t("models_filter.models")),
            (KindFilter::Datasets, words.t("models_filter.datasets")),
        ];
        if let Some(kind) = widgets::choice(ui, models.view.kind, &kinds) {
            models.view.kind = kind;
        }
    }
    widgets::subheading(ui, &words.t("models_filter.state"));
    let mut states = vec![
        (StateFilter::All, words.t("models_filter.all_states")),
        (StateFilter::Here, words.t("models_filter.here")),
        (StateFilter::Loadable, words.t("models_filter.loadable")),
    ];
    if models.has_state(StateFilter::NotReleased) {
        states.push((
            StateFilter::NotReleased,
            words.t("models_filter.not_released"),
        ));
    }
    if let Some(state) = widgets::choice(ui, models.view.state, &states) {
        models.view.state = state;
    }
}

fn space(ui: &mut Ui, models: &Models, words: &Words<'_>) {
    let Some(snapshot) = &models.snapshot else {
        return;
    };
    let language = words.language();
    widgets::subheading(ui, &words.t("models.space"));
    widgets::fact(
        ui,
        &words.t("models.space_used"),
        &numbers::size(snapshot.view.used_bytes, language),
    );
    let free = snapshot.free.map_or_else(
        || words.t("models.space_unknown"),
        |free| numbers::size(free, language),
    );
    widgets::fact(ui, &words.t("models.space_free"), &free);
}

fn sources(ui: &mut Ui, models: &Models, words: &Words<'_>, actions: &mut Vec<Action>) {
    widgets::subheading(ui, &words.t("models.sources"));
    widgets::quiet(ui, &words.t("models.sources_hint"));
    if models.checking() {
        progress_row(ui, &words.t("models.checking"), None, false);
    } else if models.snapshot.is_some() && ui.button(words.t("models.check_all")).clicked() {
        let ids = models
            .rows()
            .iter()
            .map(|row| row.entry.id.clone())
            .collect();
        actions.push(Action::Check { ids });
    }
    if let Some(checked) = models.checked {
        let (key, role): (&str, Tone) = if checked.failed > 0 {
            ("models.checked_failed", Sign::Attention.into())
        } else if checked.moved > 0 {
            ("models.checked_moved", Role::Info.into())
        } else {
            ("models.checked_current", Sign::Done.into())
        };
        widgets::marked(
            ui,
            &words.f(
                key,
                &[
                    ("current", &checked.current.to_string()),
                    ("moved", &checked.moved.to_string()),
                    ("failed", &checked.failed.to_string()),
                ],
            ),
            role,
        );
    }
    ui.add_space(theme(ui).metrics().gap_m);
    widgets::marked(ui, &words.t("models.network_note"), Role::TextMuted);
}
