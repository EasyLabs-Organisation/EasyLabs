//! The detail pane: the dataset chosen, what it holds back for checking and the first entries
//! of one part. The words of those entries and the files with their checksums are put into
//! folds, the bounds of the area into one that only experts see. Of a damaged dataset it shows
//! why it cannot be used, and how to remove it.

use super::in_front::title_id;
use super::limits::{DataViewLimits, MIB};
use super::list::{dataset_state, unavailable_note};
use super::media::card;
use super::safe_text::{file_name, inside_project, visible_line};
use super::view::{
    control_row, dataset_label, failure_card, integrity_ui, note, part_in_files, part_label,
    severity_of, size_text, whole, with_part_in_files,
};
use super::{DataArea, PreviewState, ShownPreview, WordsState};
use crate::{AreaContext, ShellRequest, UiTexts};
use easylabs_egui_kit::{
    CardContent, Icon, Severity, Sign, SmallButton, ViewState, a11y, empty_state, message_card,
    page, primary_button, small_button, state_view, status_line, theme,
};
use easylabs_ir::DatasetFormat;
use easylabs_theme::Role;
use easylabs_workbench::{
    Arg, Arrangement, DamagedDataset, DatasetInfo, Misfit, Msg, SplitIntegrity,
    training_part_misfit,
};
use egui::accesskit::Role as A11yRole;
use egui::{Align, DragValue, Frame, Label, Layout, RichText, ScrollArea, Stroke, Ui};

/// How many hex digits of a checksum the simple view shows.
const SHORT_CHECKSUM: usize = 12;

/// What a person chose in the detail pane this frame.
enum Choice {
    Split(String),
    ReloadPreview,
    CountWords,
    Train,
    /// Take back that the dataset was added.
    Undo,
    /// Check the files of the dataset.
    CheckFiles,
    Limits(DataViewLimits),
}

/// That the dataset `name` was just added, with the way to take that back, off while another
/// dataset goes. `true` when that was chosen.
fn added_ui(ui: &mut Ui, name: &str, idle: bool, texts: &UiTexts) -> bool {
    let shown = visible_line(name);
    let done = texts.format("data.import.done", &[("name", &shown)]);
    let spoken = texts.format("data.import.undo_named", &[("name", &shown)]);
    let clicked = page::button_row(ui, |ui| {
        status_line(ui, Sign::Done, &done);
        let undo = ui.add_enabled(idle, SmallButton::new(&texts.text("data.import.undo")));
        a11y::name(ui.ctx(), undo.id, &spoken, None);
        undo.clicked()
    });
    ui.add_space(theme(ui).metrics().gap_m);
    clicked
}

impl DataArea {
    /// Why `dataset` cannot be used, that nothing of it was taken away, and the way to remove it,
    /// if there is one.
    fn damaged_ui(&mut self, ui: &mut Ui, dataset: &DamagedDataset, ctx: &AreaContext<'_>) {
        let texts = ctx.texts;
        ScrollArea::vertical()
            .id_salt("data.damaged")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let gap = theme(ui).metrics().gap_m;
                page::details_title(ui, title_id(), &visible_line(&dataset.name));
                ui.add_space(gap);
                let title = texts.text("media.window.unusable");
                let known = [("dataset", dataset.name.as_str())];
                let content = card(&dataset.problem, title, &known, texts, Vec::new());
                message_card(ui, &content);
                ui.add_space(gap);
                page::hint(ui, &texts.text("data.unusable.nothing_removed"));
                if dataset.removable {
                    self.with_parts(|parts, area| {
                        parts.remove.damaged_ui(ui, &dataset.name, area, ctx);
                    });
                }
            });
    }

    /// Draws the detail pane.
    pub(super) fn detail_ui(&mut self, ui: &mut Ui, ctx: &mut AreaContext<'_>) {
        let texts = ctx.texts;
        self.follow_keyboard(ui);
        if !self.source.available() {
            unavailable_note(ui, texts);
            return;
        }
        let taken = self.with_parts(|parts, area| {
            parts
                .all_mut()
                .into_iter()
                .any(|part| part.detail_ui(ui, area, ctx))
        });
        if taken {
            return;
        }
        if let Some(dataset) = self.chosen_damaged().cloned() {
            self.damaged_ui(ui, &dataset, ctx);
            return;
        }
        let Some(dataset) = self.chosen().cloned() else {
            // With no dataset yet there is nothing to choose: say what will appear here.
            let none = matches!(&self.listing, super::Listing::Ready(found) if found.is_empty())
                && self.unusable.damaged.is_empty();
            let (title, hint) = if none {
                (
                    "data.detail.select_title_empty",
                    "data.detail.select_hint_empty",
                )
            } else {
                ("data.detail.select_title", "data.detail.select_hint")
            };
            let (title, hint) = (texts.text(title), texts.text(hint));
            empty_state(ui, Icon::Text, &title, &hint, |_| {});
            return;
        };
        let expert = ctx.state.arrangement == Arrangement::Expert;
        let mut choice = None;
        let mut details = ScrollArea::vertical()
            .id_salt("data.detail")
            .auto_shrink([false, false]);
        if self.panes.starts_at_top(&dataset.manifest.name) {
            details = details.vertical_scroll_offset(0.0);
        }
        details.show(ui, |ui| {
            let shown = dataset_label(&dataset.manifest, ctx.state.arrangement);
            let train = header_ui(ui, &dataset, shown, texts);
            let undo = self.just_added.as_deref() == Some(dataset.manifest.name.as_str())
                && added_ui(
                    ui,
                    &dataset.manifest.name,
                    !self.parts.remove.is_removing(),
                    texts,
                );
            problems_ui(ui, &dataset, texts);
            self.with_parts(|parts, area| {
                for part in parts.all_mut() {
                    part.below_parts_ui(ui, &dataset, area, ctx);
                }
            });
            choice = page::section(
                ui,
                "preview",
                &texts.text("data.preview.title"),
                Some(&texts.text("data.preview.hint")),
                |ui| self.preview_ui(ui, &dataset, expert, texts),
            );
            self.with_parts(|parts, area| {
                for part in parts.all_mut() {
                    part.dataset_ui(ui, &dataset, area, ctx);
                }
            });
            let title = texts.text("data.words.title");
            let words = page::fold(ui, "data.words", &title, expert, |ui| {
                page::hint(ui, &texts.text("data.words.hint"));
                self.words_ui(ui, texts)
            });
            choice = words.flatten().or(choice.take());
            let checking = self.checking.is_some();
            if files_fold(ui, &dataset, checking, expert, texts) {
                choice = Some(Choice::CheckFiles);
            }
            if expert {
                let title = texts.text("data.settings.title");
                let limits = page::fold(ui, "data.advanced", &title, true, |ui| {
                    self.settings_ui(ui, texts)
                });
                choice = limits.flatten().or(choice.take());
            }
            self.with_parts(|parts, area| {
                for part in parts.all_mut() {
                    part.end_ui(ui, &dataset, area, ctx);
                }
            });
            if train {
                choice = Some(Choice::Train);
            }
            if undo {
                choice = Some(Choice::Undo);
            }
        });
        match choice {
            Some(Choice::Split(split)) => self.show_split(&split, ctx),
            Some(Choice::ReloadPreview) => self.load_preview(ctx),
            Some(Choice::CountWords) => self.count_words(ctx),
            Some(Choice::Train) => {
                self.just_added = None;
                ctx.request(ShellRequest::TrainWith {
                    data: dataset.file.clone(),
                });
            }
            Some(Choice::Undo) => {
                self.just_added = None;
                let name = dataset.manifest.name.as_str();
                self.with_parts(|parts, area| parts.remove.take_back(name, area, ctx));
            }
            Some(Choice::CheckFiles) => self.check_files(ctx),
            Some(Choice::Limits(limits)) => {
                let fewer = limits.preview_items != self.limits.preview_items
                    || limits.entry_chars != self.limits.entry_chars;
                self.limits = limits;
                if fewer && !matches!(self.preview, PreviewState::Idle) {
                    self.load_preview(ctx);
                }
            }
            None => {}
        }
    }

    /// The part chooser and the first entries of the part chosen.
    fn preview_ui(
        &self,
        ui: &mut Ui,
        dataset: &DatasetInfo,
        expert: bool,
        texts: &UiTexts,
    ) -> Option<Choice> {
        let mut choice = None;
        if dataset.manifest.splits.len() > 1 {
            page::button_row(ui, |ui| {
                ui.label(texts.text("data.preview.part"));
                for split in &dataset.manifest.splits {
                    let shown = part_label(&split.name, texts);
                    let chosen = self.split.as_deref() == Some(split.name.as_str());
                    let response = match part_in_files(&split.name, expert) {
                        Some(in_files) => {
                            let in_files = RichText::new(in_files).small().weak();
                            ui.selectable_label(chosen, (shown.as_str(), in_files))
                        }
                        None => ui.selectable_label(chosen, shown.as_str()),
                    };
                    let name = texts.format("data.preview.show_part", &[("part", &shown)]);
                    a11y::name(ui.ctx(), response.id, &name, None);
                    if response.clicked() && !chosen {
                        choice = Some(Choice::Split(split.name.clone()));
                    }
                }
            });
        }
        match &self.preview {
            PreviewState::Idle => {
                if self.split.is_some() && ui.button(texts.text("data.preview.show")).clicked() {
                    choice = Some(Choice::ReloadPreview);
                }
            }
            PreviewState::Loading(task) => {
                let label = texts.text("data.preview.loading");
                let view = state_view(
                    ui,
                    ViewState::Loading {
                        label: &label,
                        progress: None,
                        cancel: true,
                    },
                );
                if view.cancel {
                    task.cancel();
                }
            }
            PreviewState::Failed(failure) => {
                let content = failure_card(
                    failure,
                    texts.text("data.preview.failed_title"),
                    texts,
                    vec![texts.text("data.preview.retry")],
                );
                let view = ui.push_id("preview_failed", |ui| {
                    state_view(ui, ViewState::Error(&content))
                });
                if view.inner.card_action == Some(0) {
                    choice = Some(Choice::ReloadPreview);
                }
            }
            PreviewState::Ready(shown) => entries_ui(ui, shown, texts),
        }
        choice
    }

    /// The button to split into words, the work while it runs, and what it found.
    fn words_ui(&self, ui: &mut Ui, texts: &UiTexts) -> Option<Choice> {
        let ready = matches!(&self.preview, PreviewState::Ready(shown) if !shown.raw.is_empty());
        match &self.words {
            WordsState::Idle => {
                let button =
                    ui.add_enabled(ready, egui::Button::new(texts.text("data.words.count")));
                button.clicked().then_some(Choice::CountWords)
            }
            WordsState::Counting(task) => {
                let label = texts.text("data.words.counting");
                let view = state_view(
                    ui,
                    ViewState::Working {
                        label: &label,
                        progress: None,
                        cancel: true,
                    },
                );
                if view.cancel {
                    task.cancel();
                }
                None
            }
            WordsState::Failed(failure) => {
                let content = failure_card(
                    failure,
                    texts.text("data.words.failed_title"),
                    texts,
                    vec![texts.text("data.words.count")],
                );
                let view = ui.push_id("words_failed", |ui| {
                    state_view(ui, ViewState::Error(&content))
                });
                (view.inner.card_action == Some(0)).then_some(Choice::CountWords)
            }
            WordsState::Ready(found) => {
                let words = texts.msg(&Msg::new("words").with(Msg::COUNT, Arg::Count(found.words)));
                let entries = entries_text(found.entries as u64, texts);
                let summary = texts.format(
                    "data.words.summary",
                    &[
                        ("words", &words),
                        ("distinct", &whole(found.distinct as u64, texts)),
                        ("entries", &entries),
                    ],
                );
                ui.add(Label::new(RichText::new(&summary).strong()).wrap());
                if found.stopped_early {
                    status_line(ui, Sign::Hint, &texts.text("data.words.stopped_early"));
                }
                if !found.top.is_empty() {
                    ui.add_space(theme(ui).metrics().gap_s);
                    top_words(ui, &found.top, texts);
                }
                ui.add_space(theme(ui).metrics().gap_s);
                let again = ui.add_enabled(
                    ready,
                    egui::Button::new(texts.text("data.words.count_again")),
                );
                again.clicked().then_some(Choice::CountWords)
            }
        }
    }

    /// The bounds of the area, behind the fold for advanced settings.
    fn settings_ui(&self, ui: &mut Ui, texts: &UiTexts) -> Option<Choice> {
        page::hint(ui, &texts.text("data.settings.hint"));
        ui.add_space(theme(ui).metrics().gap_s);
        let mut limits = self.limits;
        let mut import_mib = limits.max_import_bytes / MIB;
        let names = [
            texts.text("data.settings.preview_items"),
            texts.text("data.settings.entry_chars"),
            texts.text("data.settings.import_mib"),
        ];
        let width = page::fact_width(ui, &names.each_ref().map(String::as_str));
        let mut changed = false;
        let (low, high) = DataViewLimits::PREVIEW_ITEMS;
        changed |= number_row(
            ui,
            width,
            &names[0],
            DragValue::new(&mut limits.preview_items).range(low..=high),
        );
        let (low, high) = DataViewLimits::ENTRY_CHARS;
        changed |= number_row(
            ui,
            width,
            &names[1],
            DragValue::new(&mut limits.entry_chars)
                .range(low..=high)
                .speed(10),
        );
        let (low, high) = DataViewLimits::IMPORT_MIB;
        changed |= number_row(
            ui,
            width,
            &names[2],
            DragValue::new(&mut import_mib).range(low..=high),
        );
        if !changed {
            return None;
        }
        limits.max_import_bytes = import_mib * MIB;
        Some(Choice::Limits(limits.held()))
    }
}

/// One row of a setting: its name and its field, the field named by it. `true` if the
/// value changed.
pub(super) fn number_row(ui: &mut Ui, width: f32, label: &str, field: DragValue<'_>) -> bool {
    control_row(ui, width, label, |ui| {
        let response = ui.add(field);
        a11y::name(ui.ctx(), response.id, label, None);
        response.changed()
    })
}

/// The width `text` takes on one line.
fn text_width(ui: &Ui, text: RichText) -> f32 {
    egui::WidgetText::from(text)
        .into_galley(
            ui,
            Some(egui::TextWrapMode::Extend),
            f32::INFINITY,
            egui::TextStyle::Body,
        )
        .size()
        .x
}

/// The most frequent words as a table of two columns: the word and how often it came, the
/// counts lined up on the right, every other row on a quiet band.
fn top_words(ui: &mut Ui, top: &[(String, u64)], texts: &UiTexts) {
    let kit = theme(ui);
    let metrics = *kit.metrics();
    let muted = kit.color(Role::TextMuted);
    let word_head = texts.text("data.words.col_word");
    let times_head = texts.text("data.words.col_times");
    let rows: Vec<(String, String)> = top
        .iter()
        .map(|(word, count)| (visible_line(word), whole(*count, texts)))
        .collect();
    let gap = metrics.gap_l;
    let times_width = rows
        .iter()
        .map(|(_, count)| text_width(ui, RichText::new(count)))
        .fold(text_width(ui, RichText::new(&times_head)), f32::max);
    let word_width = rows
        .iter()
        .map(|(word, _)| text_width(ui, RichText::new(word).monospace()))
        .fold(text_width(ui, RichText::new(&word_head)), f32::max)
        .min((ui.available_width() - times_width - gap - 2.0 * metrics.gap_s).max(0.0));
    let row_width = word_width + gap + times_width + 2.0 * metrics.gap_s;
    let row_height = ui.text_style_height(&egui::TextStyle::Monospace) + metrics.gap_xs;
    let row = |ui: &mut Ui, band: bool, word: RichText, times: RichText| {
        let (rect, _) =
            ui.allocate_exact_size(egui::vec2(row_width, row_height), egui::Sense::hover());
        if band {
            ui.painter()
                .rect_filled(rect, kit.corner(metrics.radius_s), kit.color(Role::InsetBg));
        }
        let inner = rect.shrink2(egui::vec2(metrics.gap_s, 0.0));
        let word_rect =
            egui::Rect::from_min_size(inner.min, egui::vec2(word_width, inner.height()));
        let times_rect = egui::Rect::from_min_max(
            egui::pos2(inner.max.x - times_width, inner.min.y),
            inner.max,
        );
        ui.scope_builder(
            egui::UiBuilder::new()
                .max_rect(word_rect)
                .layout(Layout::left_to_right(Align::Center)),
            |ui| ui.add(Label::new(word).truncate()),
        );
        ui.scope_builder(
            egui::UiBuilder::new()
                .max_rect(times_rect)
                .layout(Layout::right_to_left(Align::Center)),
            |ui| ui.add(Label::new(times).selectable(false)),
        );
    };
    a11y::named_scope(
        ui,
        A11yRole::Table,
        &texts.text("data.words.most_frequent"),
        None,
        |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            row(
                ui,
                false,
                RichText::new(&word_head).color(muted),
                RichText::new(&times_head).color(muted),
            );
            for (index, (word, count)) in rows.iter().enumerate() {
                row(
                    ui,
                    index % 2 == 0,
                    RichText::new(word).monospace(),
                    RichText::new(count),
                );
            }
        },
    );
}

/// What the dataset is called, `shown`, as the title of the pane, its format, what is wrong with
/// its files, and the way to a training with it. `true` when that was chosen. Whether it suits
/// the model says the area Train, which knows the model.
fn header_ui(ui: &mut Ui, dataset: &DatasetInfo, shown: &str, texts: &UiTexts) -> bool {
    let name = visible_line(shown);
    let format = texts.text(match dataset.manifest.format {
        DatasetFormat::Text => "data.format.text",
        DatasetFormat::JsonLines => "data.format.json_lines",
    });
    let line = texts.format("data.detail.format", &[("format", &format)]);
    let state = dataset_state(dataset);
    let gap = theme(ui).metrics().gap_m;
    page::details_title(ui, title_id(), &name);
    page::button_row(ui, |ui| {
        if matches!(
            state,
            SplitIntegrity::Changed { .. } | SplitIntegrity::Missing
        ) {
            integrity_ui(ui, &state, texts);
        }
        ui.add(Label::new(RichText::new(line).color(theme(ui).color(Role::TextMuted))).wrap());
    });
    let misfit = training_part_misfit(dataset);
    // What is wrong with the file of the part to train on, the card below says.
    if matches!(misfit, Some(Misfit::Missing | Misfit::Changed)) {
        ui.add_space(gap);
        return false;
    }
    let label = texts.text("train_data.train_with");
    let mut button = ui
        .add_enabled_ui(misfit.is_none(), |ui| primary_button(ui, &label))
        .inner;
    match &misfit {
        Some(misfit) => {
            status_line(ui, Sign::Attention, &texts.msg(&misfit.msg()));
        }
        None => {
            let hint = texts.text("train_data.train_with_hint");
            button = button.on_hover_text(hint.as_str());
            a11y::name(ui.ctx(), button.id, &label, Some(&hint));
        }
    }
    ui.add_space(gap);
    button.clicked()
}

/// A warning card when a part changed or is missing: training on it is not safe.
fn problems_ui(ui: &mut Ui, dataset: &DatasetInfo, texts: &UiTexts) {
    let state = dataset_state(dataset);
    if severity_of(&state)
        < severity_of(&SplitIntegrity::Changed {
            expected: String::new(),
            found: String::new(),
        })
    {
        return;
    }
    // A file that is gone can be put back; one that changed cannot be removed with the dataset.
    let changed = dataset
        .splits
        .iter()
        .any(|(_, integrity)| matches!(integrity, SplitIntegrity::Changed { .. }));
    let fix = if changed {
        "data.problem.fix"
    } else {
        "data.problem.fix_missing"
    };
    let mut technical = Vec::new();
    for (split, integrity) in &dataset.splits {
        match integrity {
            SplitIntegrity::Changed { expected, found } => technical.push(format!(
                "{}: expected {}, found {}",
                visible_line(split),
                visible_line(expected),
                visible_line(found)
            )),
            SplitIntegrity::Missing => {
                technical.push(format!("{}: file missing", visible_line(split)));
            }
            SplitIntegrity::Verified | SplitIntegrity::NotChecked => {}
        }
    }
    let content = CardContent {
        severity: Severity::Warning,
        title: texts.text("data.problem.title"),
        what: texts.text("data.problem.what"),
        why: texts.text("data.problem.why"),
        fix: texts.text(fix),
        code: String::new(),
        technical: technical.join("\n"),
        actions: Vec::new(),
    };
    ui.push_id("problems", |ui| message_card(ui, &content));
    ui.add_space(theme(ui).metrics().gap_m);
}

/// The files of `dataset` with their checksums, in a fold. It starts open for experts, when a
/// file changed or is gone, and when one is not in the project. `true` if the files are to be
/// checked; that is not offered again while they are, which is `checking`.
fn files_fold(
    ui: &mut Ui,
    dataset: &DatasetInfo,
    checking: bool,
    expert: bool,
    texts: &UiTexts,
) -> bool {
    let wrong = dataset.splits.iter().any(|(_, integrity)| {
        matches!(
            integrity,
            SplitIntegrity::Changed { .. } | SplitIntegrity::Missing
        )
    });
    let outside = dataset
        .manifest
        .splits
        .iter()
        .any(|split| !inside_project(&split.file));
    let title = texts.text("data.detail.files_fold");
    let id = ("data.parts", dataset.manifest.name.as_str());
    let shown = page::fold(ui, id, &title, expert || wrong || outside, |ui| {
        page::hint(ui, &texts.text("data.detail.parts_hint"));
        parts_ui(ui, dataset, checking, expert, texts)
    });
    shown.unwrap_or(false)
}

/// The parts, one under the other, each as a list of names and values: the part, its state,
/// its file, its size and its checksum. The values wrap, so that nothing runs out of a
/// narrow pane. A part that is not checked yet has the button for it beside its state; `true`
/// if one was pressed.
fn parts_ui(
    ui: &mut Ui,
    dataset: &DatasetInfo,
    checking: bool,
    expert: bool,
    texts: &UiTexts,
) -> bool {
    let mut check = false;
    let names = [
        texts.text("data.detail.col_part"),
        texts.text("data.detail.col_state"),
        texts.text("data.detail.col_file"),
        texts.text("data.detail.col_size"),
        texts.text("data.detail.col_checksum"),
    ];
    let [
        part_name,
        state_name,
        file_name_text,
        size_name,
        checksum_name,
    ] = &names;
    let width = page::fact_width(ui, &names.each_ref().map(String::as_str));
    for (index, split) in dataset.manifest.splits.iter().enumerate() {
        if index > 0 {
            ui.separator();
        }
        let integrity = dataset
            .splits
            .iter()
            .find(|(name, _)| name == &split.name)
            .map_or(SplitIntegrity::NotChecked, |(_, state)| state.clone());
        let part = part_label(&split.name, texts);
        ui.push_id(("part", index), |ui| {
            a11y::named_scope(ui, A11yRole::Group, &part, None, |ui| {
                page::fact_row(ui, width, part_name, |ui| {
                    with_part_in_files(ui, &split.name, expert, |ui| {
                        ui.add(Label::new(RichText::new(&part).strong()).wrap());
                    });
                });
                control_row(ui, width, state_name, |ui| {
                    integrity_ui(ui, &integrity, texts);
                    if integrity == SplitIntegrity::NotChecked {
                        let label = if checking {
                            "data.check.running"
                        } else {
                            "data.check.now"
                        };
                        let button =
                            ui.add_enabled(!checking, SmallButton::new(&texts.text(label)));
                        if !checking {
                            let name = texts.format("data.check.now_named", &[("part", &part)]);
                            a11y::name(ui.ctx(), button.id, &name, None);
                        }
                        check |= button.clicked();
                    }
                });
                page::fact_row(ui, width, file_name_text, |ui| {
                    if inside_project(&split.file) {
                        ui.add(
                            Label::new(RichText::new(visible_line(&split.file)).monospace()).wrap(),
                        );
                    } else {
                        let shown = visible_line(file_name(&split.file));
                        let text = texts.format("data.detail.outside", &[("file", &shown)]);
                        status_line(ui, Sign::Problem, &text);
                    }
                });
                page::fact_row(ui, width, size_name, |ui| {
                    ui.label(size_text(split.bytes, texts));
                });
                control_row(ui, width, checksum_name, |ui| {
                    checksum_ui(ui, &part, &split.sha256, expert, texts);
                });
            });
        });
    }
    check
}

/// A checksum, short in the simple view, with a button that copies it whole. The value
/// explains the term on hover.
fn checksum_ui(ui: &mut Ui, part: &str, checksum: &str, expert: bool, texts: &UiTexts) {
    let whole = visible_line(checksum);
    let shown = if expert || whole.chars().count() <= SHORT_CHECKSUM {
        whole.clone()
    } else {
        let short: String = whole.chars().take(SHORT_CHECKSUM).collect();
        format!("{short}…")
    };
    page::button_row(ui, |ui| {
        ui.add(Label::new(RichText::new(shown).monospace()).wrap())
            .on_hover_text(texts.text("data.detail.checksum_help"));
        let copy = small_button(ui, &texts.text("data.detail.copy"));
        let name = texts.format("data.detail.copy_checksum", &[("part", part)]);
        a11y::name(ui.ctx(), copy.id, &name, None);
        if copy.clicked() {
            ui.ctx().copy_text(whole);
        }
    });
}

/// "4 entries", in the form that follows "of" and "in".
fn entries_text(count: u64, texts: &UiTexts) -> String {
    texts.msg(&Msg::new("entries").with(Msg::COUNT, Arg::Count(count)))
}

/// The entries of a preview, each as plain text in a frame.
fn entries_ui(ui: &mut Ui, shown: &ShownPreview, texts: &UiTexts) {
    let kit = theme(ui);
    let metrics = *kit.metrics();
    let count = shown.entries.len().to_string();
    let line = match shown.total {
        Some(total) => texts.format(
            "data.preview.count_of",
            &[("shown", &count), ("entries", &entries_text(total, texts))],
        ),
        None => texts.format("data.preview.count", &[("shown", &count)]),
    };
    ui.add(Label::new(RichText::new(line).strong()).wrap());
    if shown.entries.iter().any(|entry| entry.text.contains("[U+")) {
        page::hint(ui, &texts.text("data.preview.untrusted_note"));
    }
    if shown.held_back {
        status_line(ui, Sign::Hint, &texts.text("data.preview.held_back"));
    }
    if shown.entries.is_empty() {
        note(
            ui,
            &texts.text("data.preview.empty_title"),
            &texts.text("data.preview.empty_hint"),
        );
        return;
    }
    ui.add_space(metrics.gap_xs);
    for (index, entry) in shown.entries.iter().enumerate() {
        let name = texts.format(
            "data.preview.entry",
            &[("number", &(index + 1).to_string())],
        );
        a11y::named_scope(ui, A11yRole::ListItem, &name, None, |ui| {
            Frame::new()
                .fill(kit.color(Role::InsetBg))
                .stroke(Stroke::new(metrics.hairline, kit.color(Role::Border)))
                .corner_radius(kit.corner(metrics.radius_s))
                .inner_margin(kit.margin_xy(metrics.gap_s, metrics.gap_xs))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.add(Label::new(RichText::new(&entry.text).monospace()).wrap());
                    if entry.left_out > 0 {
                        let more = texts.format(
                            "data.preview.more_chars",
                            &[("count", &whole(entry.left_out as u64, texts))],
                        );
                        ui.add(
                            Label::new(RichText::new(more).color(kit.color(Role::TextMuted)))
                                .wrap(),
                        );
                    }
                });
        });
        ui.add_space(metrics.gap_xs);
    }
}
