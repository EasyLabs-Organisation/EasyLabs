//! The list pane: "Add a text file…", the file that was chosen and the import while it runs, and
//! the datasets of the project. One whose description is damaged stands among them, so that nobody
//! takes its files for lost. A project without datasets is invited to add one.

use super::add_file::{self, FileDraft};
use super::in_front;
use super::leftovers::{clean_label, is_unfinished};
use super::media::card;
use super::safe_text::{own_name, visible_line};
use super::view::{
    dataset_label, failure_card, integrity_label, integrity_ui, note, severity_of, size_text,
};
use super::{DataArea, ImportState, Listing};
use crate::{AreaContext, ShellRequest, UiTexts};
use easylabs_egui_kit::{
    CardContent, Icon, Sign, ViewState, a11y, button, empty_state, message_card, page,
    primary_button, progress_row, quiet_button, state_view, status_line, theme,
};
use easylabs_theme::Role;
use easylabs_workbench::{
    ActionId, Area, Arg, Arrangement, CoreFailure, DatasetInfo, EvaluationChoice, Msg,
    SplitIntegrity,
};
use egui::{Button, Label, RichText, ScrollArea, Ui, vec2};

/// What a person chose in the list pane this frame.
enum Choice {
    /// Choose a file to add.
    Import,
    /// Add the file that was chosen.
    Take,
    Read,
    Select(String),
    /// Show why a dataset is damaged.
    SelectDamaged(String),
    /// Remove what a stopped step left under the name of the file that was refused.
    Clean(String),
    /// Put the card of a refused file away and show the dataset that has its name.
    ShowThere(String),
    /// Show the area Library, which offers ready-made datasets; nothing is loaded by it.
    Browse,
    /// Put the chosen file, or the card of a failure, away.
    DismissImport,
}

/// The worst state among the parts of `dataset`.
pub fn dataset_state(dataset: &DatasetInfo) -> SplitIntegrity {
    dataset
        .splits
        .iter()
        .map(|(_, integrity)| integrity)
        .max_by_key(|integrity| severity_of(integrity))
        .cloned()
        .unwrap_or(SplitIntegrity::NotChecked)
}

/// "2 parts": how many parts a dataset has, in words.
fn parts_text(dataset: &DatasetInfo, texts: &UiTexts) -> String {
    texts.msg(&Msg::new("parts").with(Msg::COUNT, Arg::Count(dataset.manifest.splits.len() as u64)))
}

/// "2 parts · Verified": how many parts and their worst state, in words.
fn summary(dataset: &DatasetInfo, texts: &UiTexts) -> String {
    let (state, _) = integrity_label(&dataset_state(dataset), texts);
    texts.format(
        "data.list.summary",
        &[("parts", &parts_text(dataset, texts)), ("state", &state)],
    )
}

/// "1.2 MB · with unseen data": the size of the files, and whether one is held back.
fn size_line(dataset: &DatasetInfo, texts: &UiTexts) -> String {
    let parts = &dataset.manifest.splits;
    let bytes = parts
        .iter()
        .map(|part| part.bytes)
        .fold(0_u64, u64::saturating_add);
    let size = size_text(bytes, texts);
    if parts
        .iter()
        .any(|part| part.name == EvaluationChoice::HELD_OUT)
    {
        texts.format("data.list.with_check", &[("size", &size)])
    } else {
        size
    }
}

/// The note shown in both panes while there is no source of datasets.
pub fn unavailable_note(ui: &mut Ui, texts: &UiTexts) {
    note(
        ui,
        &texts.text("data.unavailable.title"),
        &texts.text("data.unavailable.hint"),
    );
}

impl DataArea {
    /// Draws the list pane.
    pub(super) fn list_ui(&mut self, ui: &mut Ui, ctx: &mut AreaContext<'_>) {
        let texts = ctx.texts;
        self.panes.list_is_drawn(ui);
        let focus = std::mem::take(&mut self.focus_selected);
        // The button is there once the list is read again.
        let ready = matches!(self.listing, Listing::Ready(_));
        let focus_add = ready && std::mem::take(&mut self.focus_add);
        let choice = ScrollArea::vertical()
            .id_salt("data.list")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                if !self.source.available() {
                    unavailable_note(ui, texts);
                    return None;
                }
                let expert = ctx.state.arrangement == Arrangement::Expert;
                let imported = self.import_ui(ui, expert, texts);
                let choice = imported.or_else(|| self.listing_ui(ui, focus, focus_add, ctx));
                self.with_parts(|parts, area| {
                    for part in parts.all_mut() {
                        part.list_ui(ui, area, ctx);
                    }
                });
                choice
            })
            .inner;
        match choice {
            Some(Choice::Import) => self.choose_file(ctx),
            Some(Choice::Take) => self.take_file(ctx),
            Some(Choice::Read) => self.read(ctx),
            Some(Choice::Select(name)) => {
                self.select(&name, ctx);
                self.show_details(ui, ctx);
            }
            Some(Choice::SelectDamaged(name)) => {
                self.select_damaged(&name);
                self.show_details(ui, ctx);
            }
            Some(Choice::Clean(name)) => self.clean_wanted = Some(name),
            Some(Choice::ShowThere(name)) => {
                self.import = ImportState::Idle;
                self.select(&name, ctx);
                self.focus_selected = true;
                in_front::details(ctx);
            }
            Some(Choice::DismissImport) => {
                self.import = ImportState::Idle;
                self.focus_add = true;
            }
            Some(Choice::Browse) => {
                ctx.request(ShellRequest::Run(ActionId::GoTo(Area::Library)));
            }
            None => {}
        }
    }

    /// The list in the state it is in: being read, stopped, failed, empty or ready. The
    /// dataset chosen takes the keyboard focus with `focus`, "Add a text file…" with `focus_add`.
    fn listing_ui(
        &self,
        ui: &mut Ui,
        focus: bool,
        focus_add: bool,
        ctx: &AreaContext<'_>,
    ) -> Option<Choice> {
        let texts = ctx.texts;
        let gap = theme(ui).metrics().gap_m;
        // The form of the chosen file has a button of its own for another one.
        let busy = !matches!(self.import, ImportState::Idle | ImportState::Failed(..));
        match &self.listing {
            Listing::NotAsked | Listing::Reading(_) => {
                let label = texts.text("data.list.reading");
                let view = state_view(
                    ui,
                    ViewState::Loading {
                        label: &label,
                        progress: None,
                        cancel: true,
                    },
                );
                if view.cancel
                    && let Listing::Reading(task) = &self.listing
                {
                    task.cancel();
                }
                None
            }
            Listing::Stopped => {
                let title = texts.text("data.list.stopped_title");
                let hint = texts.text("data.list.stopped_hint");
                let action = texts.text("data.list.read_again");
                let view = state_view(
                    ui,
                    ViewState::Empty {
                        title: &title,
                        hint: &hint,
                        action: Some(&action),
                    },
                );
                view.action.then_some(Choice::Read)
            }
            Listing::Failed(failure) => {
                let content = failure_card(
                    failure,
                    texts.text("data.list.failed_title"),
                    texts,
                    vec![texts.text("data.list.read_again")],
                );
                let view = ui.push_id("read_failed", |ui| {
                    state_view(ui, ViewState::Error(&content))
                });
                (view.inner.card_action == Some(0)).then_some(Choice::Read)
            }
            Listing::Ready(found) if found.is_empty() && self.unusable.is_empty() => {
                let title = texts.text("data.list.empty_title");
                let hint = texts.text("empty.data");
                empty_state(ui, Icon::Data, &title, &hint, |ui| {
                    if busy {
                        return None;
                    }
                    let add = primary_button(ui, &texts.text("data.list.add_file"));
                    if focus_add {
                        add.request_focus();
                    }
                    page::hint(ui, &texts.text("data.drop.hint"));
                    ui.add_space(gap);
                    page::hint(ui, &texts.text("data.list.no_file"));
                    let ready =
                        quiet_button(ui, Icon::Library, &texts.text("data.list.ready_made"));
                    if add.clicked() {
                        Some(Choice::Import)
                    } else {
                        ready.clicked().then_some(Choice::Browse)
                    }
                })
            }
            Listing::Ready(found) => {
                let mut chosen = None;
                if !busy {
                    let add = button(ui, Icon::Add, &texts.text("data.list.add_file"));
                    if focus_add {
                        add.request_focus();
                    }
                    if add.clicked() {
                        chosen = Some(Choice::Import);
                    }
                }
                ui.add_space(gap);
                let selected = self.selected.as_deref();
                for dataset in found {
                    let name = &dataset.manifest.name;
                    let is_selected = selected == Some(name.as_str());
                    let picked = ui
                        .push_id(("dataset", name), |ui| {
                            let shown = dataset_label(&dataset.manifest, ctx.state.arrangement);
                            let focus = focus && is_selected;
                            row(ui, dataset, shown, is_selected, focus, texts)
                        })
                        .inner;
                    if picked {
                        chosen = Some(Choice::Select(name.clone()));
                    }
                }
                for dataset in &self.unusable.damaged {
                    let name = &dataset.name;
                    let is_selected = self.damaged.as_ref() == Some(name);
                    let picked = ui
                        .push_id(("damaged", name), |ui| {
                            damaged_row(ui, name, is_selected, texts)
                        })
                        .inner;
                    if picked {
                        chosen = Some(Choice::SelectDamaged(name.clone()));
                    }
                }
                chosen
            }
        }
    }

    /// The file that was chosen, the import while it runs, or the card of its failure.
    fn import_ui(&mut self, ui: &mut Ui, expert: bool, texts: &UiTexts) -> Option<Choice> {
        let gap = theme(ui).metrics().gap_s;
        let focus = std::mem::take(&mut self.focus_take);
        let running = match &mut self.import {
            ImportState::Idle => return None,
            ImportState::Asking(draft) => {
                return match draft.ui(ui, focus, expert, texts)? {
                    add_file::Act::Take => Some(Choice::Take),
                    add_file::Act::OtherFile => Some(Choice::Import),
                    add_file::Act::Discard => Some(Choice::DismissImport),
                };
            }
            ImportState::Failed(failure, draft) => {
                let name = draft.as_ref().map(FileDraft::dataset_name);
                // What a stopped step left under the name can be removed right here.
                let rest = name.as_ref().filter(|_| is_unfinished(failure));
                // The dataset that has the name already can be looked at right here.
                let there = name
                    .as_ref()
                    .filter(|_| failure.code == NAME_TAKEN)
                    .and_then(|name| {
                        let Listing::Ready(found) = &self.listing else {
                            return None;
                        };
                        let mut names = found.iter().map(|dataset| &dataset.manifest.name);
                        names
                            .find(|other| other.eq_ignore_ascii_case(name))
                            .cloned()
                    });
                // The two never come together: the codes differ.
                let mut actions: Vec<String> =
                    rest.iter().map(|name| clean_label(name, texts)).collect();
                if there.is_some() {
                    actions.push(texts.text("data.import.show_there"));
                }
                let first = actions.len();
                actions.push(texts.text("data.import.try_other"));
                actions.push(texts.text("data.import.dismiss"));
                let content = refused_card(failure, draft.as_ref(), texts, actions);
                let chosen = ui
                    .push_id("import_failed", |ui| message_card(ui, &content))
                    .inner;
                ui.add_space(gap);
                return match chosen? {
                    chosen if chosen < first => match (rest, there) {
                        (Some(name), _) => Some(Choice::Clean(name.clone())),
                        (None, there) => there.map(Choice::ShowThere),
                    },
                    chosen if chosen == first => Some(Choice::Import),
                    _ => Some(Choice::DismissImport),
                };
            }
            ImportState::Choosing(..) => "data.import.choosing",
            ImportState::Running(..) => "data.import.running",
        };
        let label = texts.text(running);
        let progress = self.import_progress;
        let row = a11y::named_scope(ui, egui::accesskit::Role::Group, &label, None, |ui| {
            progress_row(ui, &label, progress, true)
        });
        if row.inner {
            self.cancel_import();
        }
        ui.add_space(gap);
        None
    }
}

/// The code of a file refused because the project has a dataset of its name.
const NAME_TAKEN: &str = "EL-DATA-013";

/// The card for the file of `draft`, or one that was not even looked at, that was not added.
/// The general advice for a name that is taken is to choose another one or to remove the
/// dataset; here a dataset is named after its file, so the card speaks of the name of the file.
fn refused_card(
    failure: &CoreFailure,
    draft: Option<&FileDraft>,
    texts: &UiTexts,
    actions: Vec<String>,
) -> CardContent {
    let title = texts.text("data.import.failed_title");
    let Some(draft) = draft else {
        return card(failure, title, &[], texts, actions);
    };
    let (file, name) = (own_name(&draft.path), draft.dataset_name());
    let known = [("file", file.as_str()), ("dataset", name.as_str())];
    let card = card(failure, title, &known, texts, actions);
    if failure.code != NAME_TAKEN {
        return card;
    }
    CardContent {
        what: texts.format("data.import.taken_what", &[("name", &name)]),
        fix: texts.text("data.import.taken_fix"),
        ..card
    }
}

/// A dataset whose description is damaged: a row like the others, with a sign and the word for
/// it. `true` when it was chosen.
fn damaged_row(ui: &mut Ui, name: &str, selected: bool, texts: &UiTexts) -> bool {
    let metrics = *theme(ui).metrics();
    let name = visible_line(name);
    let state = texts.text("media.window.unusable");
    let response = ui.add(
        Button::selectable(selected, RichText::new(&name).strong())
            .min_size(vec2(ui.available_width(), metrics.min_interactive))
            .truncate(),
    );
    a11y::name(ui.ctx(), response.id, &name, Some(&state));
    ui.horizontal_wrapped(|ui| {
        // Below the name, which stands inside its button.
        ui.add_space(ui.spacing().button_padding.x);
        status_line(ui, Sign::Problem, &state);
    });
    ui.add_space(metrics.gap_s);
    response.clicked()
}

/// One dataset in the list: a row the width of the pane with what it is called, `shown`, to
/// choose it, and below it its size, or what is wrong with its files. `true` when it was chosen.
fn row(
    ui: &mut Ui,
    dataset: &DatasetInfo,
    shown: &str,
    selected: bool,
    focus: bool,
    texts: &UiTexts,
) -> bool {
    let kit = theme(ui);
    let metrics = *kit.metrics();
    let name = visible_line(shown);
    let summary = summary(dataset, texts);
    let state = dataset_state(dataset);
    let width = ui.available_width();
    let response = ui.add(
        Button::selectable(selected, RichText::new(&name).strong())
            .min_size(vec2(width, metrics.min_interactive))
            .truncate(),
    );
    a11y::name(ui.ctx(), response.id, &name, Some(&summary));
    if focus {
        response.request_focus();
    }
    ui.horizontal_wrapped(|ui| {
        ui.add_space(ui.spacing().button_padding.x);
        if matches!(
            state,
            SplitIntegrity::Changed { .. } | SplitIntegrity::Missing
        ) {
            integrity_ui(ui, &state, texts);
        } else {
            let line = size_line(dataset, texts);
            let muted = kit.color(Role::TextMuted);
            ui.add(Label::new(RichText::new(line).color(muted)).selectable(false));
        }
    });
    ui.add_space(metrics.gap_s);
    response.clicked()
}

#[cfg(test)]
mod tests {
    use super::super::ChosenFile;
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn a_file_that_was_not_added_says_what_to_do_about_it() {
        let draft = FileDraft::of(
            ChosenFile {
                path: PathBuf::from("My Notes.txt"),
                bytes: 9,
            },
            None,
        );
        for language in easylabs_i18n::LANGUAGES {
            let texts = UiTexts::new(language).unwrap();
            let shown = |code: &str| {
                let failure = CoreFailure::other(code, "details");
                refused_card(&failure, Some(&draft), &texts, Vec::new())
            };
            // Another encoding, an empty file, one that changed meanwhile.
            for code in ["EL-DATA-101", "EL-DATA-017", "EL-DATA-039"] {
                let card = shown(code);
                let explained = texts.general().explain(code, &[("file", "My Notes.txt")]);
                assert_eq!(card.fix, explained.fix, "{code}");
                assert!(!card.what.contains("[missing"), "{}", card.what);
            }
            assert!(shown("EL-DATA-017").what.contains("My Notes.txt"));
            // There is no field for the name: another file name helps, or removing the old one.
            let taken = shown(NAME_TAKEN);
            assert!(taken.what.contains("my_notes"), "{}", taken.what);
            assert_eq!(taken.fix, texts.text("data.import.taken_fix"));
            for part in [&taken.what, &taken.why, &taken.fix] {
                assert!(!part.is_empty() && !part.contains("[missing"), "{part}");
            }
        }
    }
}
