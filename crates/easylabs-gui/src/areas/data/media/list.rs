//! The media datasets in the list pane: what the part is doing, the way to add a folder, the
//! datasets, and what stopped imports left. While there is nothing of them, most people see one
//! closed line only.

use super::{Act, MediaPart, card};
use crate::UiTexts;
use crate::areas::data::safe_text::visible_line;
use crate::areas::data::view::{size_text, whole};
use easylabs_egui_kit::page::fold_header;
use easylabs_egui_kit::{
    Sign, ViewState, a11y, message_card, page, progress_row, state_view, status_line, theme,
};
use easylabs_theme::Role;
use easylabs_workbench::MediaDatasetInfo;
use egui::accesskit::Role as A11yRole;
use egui::{Button, Label, RichText, Ui, vec2};

/// "12 files, 3.4 MB": what a dataset holds, also if that is more than the profile allows, or
/// that it cannot be used.
fn summary(dataset: &MediaDatasetInfo, texts: &UiTexts) -> String {
    let key = match (&dataset.problem, dataset.beyond) {
        (Some(_), None) => return texts.text("media.window.unusable"),
        (_, Some(_)) => "media.window.beyond",
        (None, None) => "media.window.summary",
    };
    texts.format(
        key,
        &[
            ("count", &whole(dataset.files, texts)),
            ("size", &size_text(dataset.bytes, texts)),
        ],
    )
}

impl MediaPart {
    /// The part of the list pane; `focus_add` puts the keyboard focus on the button that adds
    /// a folder.
    pub(super) fn pane_ui(
        &self,
        ui: &mut Ui,
        focus_add: bool,
        expert: bool,
        texts: &UiTexts,
    ) -> Option<Act> {
        let metrics = *theme(ui).metrics();
        ui.add_space(metrics.gap_m);
        if !expert && self.has_nothing_to_show(texts) {
            return self.folded_ui(ui, focus_add, texts);
        }
        page::subheading(ui, &texts.text("media.window.title"));
        page::hint(ui, &texts.text("media.window.intro"));
        ui.add_space(metrics.gap_xs);
        let mut act = self.work_ui(ui, texts);
        if let Some((title, failure)) = &self.failure {
            let close = vec![texts.text("media.window.close")];
            let content = card(failure, texts.text(title), &[], texts, close);
            let closed = ui
                .push_id("media_failure", |ui| message_card(ui, &content))
                .inner;
            act = act.or(closed.map(|_| Act::CloseFailure));
            ui.add_space(metrics.gap_s);
        }
        act.or(self.listing_ui(ui, focus_add, texts))
    }

    /// Whether there is nothing to see of this kind: no dataset and no rest, nothing running and
    /// nothing that went wrong. Also while the list is still read, so that nothing jumps.
    fn has_nothing_to_show(&self, texts: &UiTexts) -> bool {
        let empty = self
            .listing
            .value
            .as_ref()
            .is_none_or(|found| found.datasets.is_empty() && found.unfinished.is_empty());
        let stopped = self.listing.stopped && self.listing.task.is_none();
        empty
            && !stopped
            && self.listing.failure.is_none()
            && self.failure.is_none()
            && self.progress_text(texts).is_none()
    }

    /// One closed line that opens to say what this is for, with the button that adds a folder.
    fn folded_ui(&self, ui: &mut Ui, focus_add: bool, texts: &UiTexts) -> Option<Act> {
        let title = texts.text("media.window.title");
        let shown = fold_header(ui, RichText::new(&title).strong())
            .id_salt("data.media")
            // The button is to take the keyboard focus, so it has to be there.
            .open(focus_add.then_some(true))
            .show(ui, |ui| {
                page::hint(ui, &texts.text("media.window.short"));
                let ready = self.listing.value.is_some() && self.is_idle();
                ready.then(|| add_button(ui, focus_add, texts)).flatten()
            });
        a11y::name(ui.ctx(), shown.header_response.id, &title, None);
        shown.body_returned.flatten()
    }

    /// What runs, with the way to stop it if there is one.
    fn work_ui(&self, ui: &mut Ui, texts: &UiTexts) -> Option<Act> {
        let (label, progress) = self.progress_text(texts)?;
        let cancellable = !matches!(
            self.work,
            super::Work::Removing(..) | super::Work::Cleaning(..)
        );
        let cancel = a11y::named_scope(ui, A11yRole::Group, &label, None, |ui| {
            progress_row(ui, &label, progress, cancellable)
        })
        .inner;
        ui.add_space(theme(ui).metrics().gap_s);
        cancel.then_some(Act::Cancel)
    }

    fn listing_ui(&self, ui: &mut Ui, focus_add: bool, texts: &UiTexts) -> Option<Act> {
        let again = texts.text("media.window.read_again");
        let Some(found) = &self.listing.value else {
            if let Some(failure) = &self.listing.failure {
                let title = texts.text("media.window.read_failed");
                let content = card(failure, title, &[], texts, vec![again]);
                let view = ui.push_id("media_read_failed", |ui| {
                    state_view(ui, ViewState::Error(&content))
                });
                return view.inner.card_action.map(|_| Act::Read);
            }
            if self.listing.stopped && self.listing.task.is_none() {
                let view = state_view(
                    ui,
                    ViewState::Empty {
                        title: &texts.text("media.window.stopped_title"),
                        hint: &texts.text("media.window.stopped_hint"),
                        action: Some(&again),
                    },
                );
                return view.action.then_some(Act::Read);
            }
            // Only descriptions are read, which takes no time worth a button; the status bar
            // can stop it.
            let label = texts.text("media.window.reading");
            state_view(
                ui,
                ViewState::Loading {
                    label: &label,
                    progress: None,
                    cancel: false,
                },
            );
            return None;
        };
        let idle = self.is_idle();
        if found.datasets.is_empty() && found.unfinished.is_empty() {
            page::hint(ui, &texts.text("media.window.empty"));
        }
        let mut act = idle.then(|| add_button(ui, focus_add, texts)).flatten();
        ui.add_space(theme(ui).metrics().gap_xs);
        for dataset in &found.datasets {
            let selected = self.chosen.as_ref() == Some(&dataset.name);
            let picked = ui
                .push_id(("media", &dataset.name), |ui| {
                    row(ui, dataset, selected, texts)
                })
                .inner;
            if picked {
                act = Some(Act::Open(dataset.name.clone()));
            }
        }
        for name in &found.unfinished {
            let clean = ui
                .push_id(("media_unfinished", name), |ui| {
                    unfinished_row(ui, name, idle, texts)
                })
                .inner;
            if clean {
                act = Some(Act::Clean(vec![name.clone()]));
            }
        }
        act
    }
}

/// The button that adds a folder of pictures, sounds or videos.
fn add_button(ui: &mut Ui, focus: bool, texts: &UiTexts) -> Option<Act> {
    let add = texts.text("media.window.add");
    let button = ui.button(add.as_str());
    a11y::name(
        ui.ctx(),
        button.id,
        &add,
        Some(&texts.text("media.window.add_hint")),
    );
    if focus {
        button.request_focus();
    }
    button.clicked().then_some(Act::Choose)
}

/// One dataset: a row the width of the pane to choose it, and below it what it holds. `true`
/// when it was chosen.
fn row(ui: &mut Ui, dataset: &MediaDatasetInfo, selected: bool, texts: &UiTexts) -> bool {
    let kit = theme(ui);
    let metrics = *kit.metrics();
    let name = visible_line(&dataset.name);
    let summary = summary(dataset, texts);
    let response = ui.add(
        Button::selectable(selected, RichText::new(&name).strong())
            .min_size(vec2(ui.available_width(), metrics.min_interactive))
            .truncate(),
    );
    a11y::name(ui.ctx(), response.id, &name, Some(&summary));
    ui.horizontal_wrapped(|ui| {
        ui.add_space(metrics.gap_s);
        if dataset.beyond.is_some() {
            status_line(ui, Sign::Attention, &summary);
        } else if dataset.problem.is_some() {
            status_line(ui, Sign::Problem, &summary);
        } else {
            let text = RichText::new(&summary).color(kit.color(Role::TextMuted));
            ui.add(Label::new(text).selectable(false));
        }
    });
    ui.add_space(metrics.gap_s);
    response.clicked()
}

/// What a stopped import left, with the way to remove it. `true` when that was chosen.
fn unfinished_row(ui: &mut Ui, name: &str, idle: bool, texts: &UiTexts) -> bool {
    let name = visible_line(name);
    let title = texts.format("media.window.unfinished", &[("name", &name)]);
    let label = texts.format("media.window.clean", &[("name", &name)]);
    let clicked = a11y::named_scope(ui, A11yRole::Group, &title, None, |ui| {
        status_line(ui, Sign::Attention, &title);
        ui.add_enabled_ui(idle, |ui| ui.button(label.as_str()))
            .inner
            .clicked()
    })
    .inner;
    ui.add_space(theme(ui).metrics().gap_s);
    clicked
}
