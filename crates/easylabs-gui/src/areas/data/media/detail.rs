//! A media dataset in the detail pane: what it holds, the ways to check, describe and remove
//! it, and the result of the last step. No picture is shown and no file is played: nothing
//! here decodes one.

use super::{Act, Focus, Found, MediaPart, card};
use crate::UiTexts;
use crate::areas::data::in_front::title_id;
use crate::areas::data::safe_text::visible_line;
use crate::areas::data::view::{size_text, whole};
use easylabs_egui_kit::{Sign, a11y, message_card, page, primary_button, status_line, theme};
use easylabs_workbench::{
    CoreFailure, DetailsCount, MediaDatasetInfo, MediaDescription, MediaImportInfo, MediaKind,
    MediaSkip, SkippedFile,
};
use egui::accesskit::Role as A11yRole;
use egui::{Label, RichText, ScrollArea, Ui};

/// The most skipped files, files with another ending and labels that are listed; the rest is
/// counted.
const MOST_LISTED: usize = 20;

fn kind_text(kind: MediaKind, texts: &UiTexts) -> String {
    texts.text(match kind {
        MediaKind::Image => "media.window.pictures",
        MediaKind::Audio => "media.window.sounds",
        MediaKind::Video => "media.window.videos",
    })
}

/// Why `file` was not taken, in the words of the explanation of its code.
fn skip_text(file: &SkippedFile, texts: &UiTexts) -> String {
    let value = match &file.reason {
        MediaSkip::InvalidName { reason } | MediaSkip::InvalidLabel { reason } => {
            Some(("reason", visible_line(reason)))
        }
        MediaSkip::DeceptiveName { character } => Some(("character", visible_line(character))),
        MediaSkip::NameCase { other } => Some(("other", visible_line(other))),
        MediaSkip::TooDeep { limit } | MediaSkip::NameTooLong { limit } => {
            Some(("limit", whole(*limit as u64, texts)))
        }
        MediaSkip::TooLarge { limit } => Some(("limit", whole(*limit, texts))),
        MediaSkip::Damaged { format } => Some(("format", visible_line(format))),
        MediaSkip::Unreadable { detail } => Some(("detail", visible_line(detail))),
        MediaSkip::Link
        | MediaSkip::NameNotUnicode
        | MediaSkip::Empty
        | MediaSkip::Executable
        | MediaSkip::Unknown
        | MediaSkip::NotAFile
        | MediaSkip::Changed => None,
    };
    let known: Vec<(&str, &str)> = value
        .iter()
        .map(|(name, value)| (*name, value.as_str()))
        .collect();
    texts.general().explain(file.reason.code(), &known).what
}

/// One wrapped line of a list.
fn line(ui: &mut Ui, text: &str) {
    ui.add(Label::new(RichText::new(text)).wrap());
}

/// "and 12 more", if a list of `count` items shows only `listed` of them.
fn more_ui(ui: &mut Ui, count: u64, listed: usize, texts: &UiTexts) {
    let left = count.saturating_sub(listed.min(MOST_LISTED) as u64);
    if left > 0 {
        let left = whole(left, texts);
        page::hint(ui, &texts.format("media.window.more", &[("count", &left)]));
    }
}

/// What the pictures say about where, when and with which device they were made.
fn details_ui(ui: &mut Ui, details: &DetailsCount, texts: &UiTexts) {
    for (sign, key, count) in [
        (Sign::Attention, "media.details_found", details.found),
        (Sign::Done, "media.details_none_found", details.none_found),
        (Sign::Hint, "media.details_not_checked", details.not_checked),
    ] {
        if count > 0 {
            let count = whole(count, texts);
            status_line(ui, sign, &texts.format(key, &[("count", &count)]));
        }
    }
}

impl MediaPart {
    /// Draws `dataset`, from its top with `from_top`.
    pub(super) fn dataset_detail_ui(
        &mut self,
        ui: &mut Ui,
        dataset: &MediaDatasetInfo,
        from_top: bool,
        texts: &UiTexts,
    ) -> Option<Act> {
        let focus = self
            .focus
            .take_if(|focus| matches!(focus, Focus::Keep | Focus::Remove));
        let name = visible_line(&dataset.name);
        let mut details = ScrollArea::vertical()
            .id_salt("data.media.detail")
            .auto_shrink([false, false]);
        if from_top {
            details = details.vertical_scroll_offset(0.0);
        }
        details
            .show(ui, |ui| {
                page::details_title(ui, title_id(), &name);
                let gap = theme(ui).metrics().gap_m;
                if let Some(problem) = &dataset.problem {
                    ui.add_space(gap);
                    problem_ui(ui, dataset, problem, texts);
                    // Of a dataset that is only too large the steps are offered all the same.
                    dataset.beyond?;
                } else {
                    status_line(
                        ui,
                        Sign::Attention,
                        &texts.text("media.training_not_possible"),
                    );
                }
                ui.add_space(gap);
                let title = texts.text("media.window.content");
                let mut act = page::section(ui, "media.content", &title, None, |ui| {
                    let files = whole(dataset.files, texts);
                    page::fact(ui, &texts.text("media.window.files"), &files, false);
                    for (kind, count) in &dataset.kinds {
                        let count = whole(*count, texts);
                        page::fact(ui, &kind_text(*kind, texts), &count, false);
                    }
                    let size = size_text(dataset.bytes, texts);
                    page::fact(ui, &texts.text("media.window.size"), &size, false);
                    ui.add_space(theme(ui).metrics().gap_s);
                    if self.confirming {
                        confirm_ui(ui, dataset, focus == Some(Focus::Keep), texts)
                    } else {
                        let remove = focus == Some(Focus::Remove);
                        steps_ui(ui, dataset, self.is_idle(), remove, texts)
                    }
                });
                if let Some(report) = &self.report
                    && report.about == dataset.name
                {
                    let result = report_ui(ui, dataset, &report.found, texts);
                    act = act.or(result);
                }
                act
            })
            .inner
    }
}

/// Why `dataset` cannot be used, or that it is only larger than the profile allows.
fn problem_ui(ui: &mut Ui, dataset: &MediaDatasetInfo, problem: &CoreFailure, texts: &UiTexts) {
    let name = visible_line(&dataset.name);
    let content = match dataset.beyond {
        None => {
            let title = texts.text("media.window.unusable");
            card(problem, title, &[("dataset", &name)], texts, Vec::new())
        }
        Some(most) => {
            let known: [(&str, &str); 5] = [
                ("dataset", &name),
                ("files", &whole(dataset.files, texts)),
                ("bytes", &whole(dataset.bytes, texts)),
                ("max_files", &whole(most.files, texts)),
                ("max_bytes", &whole(most.bytes, texts)),
            ];
            let title = texts.text("media.window.beyond_title");
            card(problem, title, &known, texts, Vec::new())
        }
    };
    message_card(ui, &content);
}

/// The steps on a dataset; the last one takes the keyboard focus with `focus_remove`.
fn steps_ui(
    ui: &mut Ui,
    dataset: &MediaDatasetInfo,
    idle: bool,
    focus_remove: bool,
    texts: &UiTexts,
) -> Option<Act> {
    let mut act = None;
    page::button_row(ui, |ui| {
        ui.add_enabled_ui(idle, |ui| {
            let step = |ui: &mut Ui, label: &str, hint: &str| {
                let label = texts.text(label);
                let hint = texts.text(hint);
                let button = ui.button(label.as_str());
                a11y::name(ui.ctx(), button.id, &label, Some(&hint));
                button.on_hover_text(hint)
            };
            if step(ui, "media.window.check", "media.window.check_hint").clicked() {
                act = Some(Act::Check(dataset.name.clone()));
            }
            if step(ui, "media.window.describe", "media.window.describe_hint").clicked() {
                act = Some(Act::Describe(dataset.name.clone()));
            }
            let remove = step(ui, "media.window.remove", "media.window.remove_hint");
            if focus_remove {
                remove.request_focus();
            }
            if remove.clicked() {
                act = Some(Act::AskRemove);
            }
        });
    });
    if !idle {
        status_line(ui, Sign::Hint, &texts.text("media.window.busy"));
    }
    act
}

/// The question before a dataset is removed. The answer that keeps it comes first.
fn confirm_ui(
    ui: &mut Ui,
    dataset: &MediaDatasetInfo,
    focus_keep: bool,
    texts: &UiTexts,
) -> Option<Act> {
    let question = texts.format(
        "media.window.remove_question",
        &[
            ("name", &visible_line(&dataset.name)),
            ("count", &whole(dataset.files, texts)),
        ],
    );
    a11y::named_scope(ui, A11yRole::Group, &question, None, |ui| {
        status_line(ui, Sign::Attention, &question);
        let mut act = None;
        page::button_row(ui, |ui| {
            let keep = primary_button(ui, &texts.text("media.window.keep"));
            if focus_keep {
                keep.request_focus();
            }
            if keep.clicked() {
                act = Some(Act::Keep);
            }
            if ui.button(texts.text("media.window.remove_now")).clicked() {
                act = Some(Act::Remove(dataset.name.clone()));
            }
        });
        act
    })
    .inner
}

/// What the last step gave.
fn report_ui(
    ui: &mut Ui,
    dataset: &MediaDatasetInfo,
    found: &Found,
    texts: &UiTexts,
) -> Option<Act> {
    let close = texts.text("media.window.close");
    let title = match found {
        Found::Imported(_) => "media.window.imported_title",
        Found::Checked(_) => "media.window.checked_title",
        Found::Described(_) => "media.window.described_title",
        Found::Failed(title, failure) => {
            let name = visible_line(&dataset.name);
            let known = [("dataset", name.as_str())];
            let content = card(failure, texts.text(title), &known, texts, vec![close]);
            return message_card(ui, &content).map(|_| Act::CloseReport);
        }
    };
    page::section(ui, "media.report", &texts.text(title), None, |ui| {
        match found {
            Found::Imported(info) => imported_ui(ui, info, texts),
            Found::Checked(check) => {
                let line = texts.format(
                    "media.window.checked",
                    &[
                        ("count", &whole(check.files, texts)),
                        ("size", &size_text(check.bytes, texts)),
                    ],
                );
                status_line(ui, Sign::Done, &line);
            }
            Found::Described(described) => described_ui(ui, described, texts),
            Found::Failed(..) => {}
        }
        ui.add_space(theme(ui).metrics().gap_s);
        ui.button(close).clicked().then_some(Act::CloseReport)
    })
}

/// What an import took in, what it left out and what it noticed.
fn imported_ui(ui: &mut Ui, info: &MediaImportInfo, texts: &UiTexts) {
    status_line(
        ui,
        Sign::Done,
        &texts.format(
            "media.window.done",
            &[
                ("name", &visible_line(&info.dataset.name)),
                ("count", &whole(info.dataset.files, texts)),
            ],
        ),
    );
    details_ui(ui, &info.photo_details, texts);
    if info.unlabeled > 0 {
        let count = whole(info.unlabeled, texts);
        let text = texts.format("media.window.unlabeled", &[("count", &count)]);
        status_line(ui, Sign::Hint, &text);
    }
    if info.skipped_count > 0 {
        let count = whole(info.skipped_count, texts);
        let title = texts.format("media.window.skipped", &[("count", &count)]);
        status_line(ui, Sign::Attention, &title);
        page::fold(
            ui,
            "media.skipped",
            &texts.text("media.window.skipped_list"),
            info.skipped_count <= 5,
            |ui| {
                for file in info.skipped.iter().take(MOST_LISTED) {
                    line(
                        ui,
                        &format!(
                            "{}: {} ({})",
                            visible_line(&file.name),
                            skip_text(file, texts),
                            file.reason.code()
                        ),
                    );
                }
                more_ui(ui, info.skipped_count, info.skipped.len(), texts);
            },
        );
    }
    if info.mismatched_count > 0 {
        let count = whole(info.mismatched_count, texts);
        let title = texts.format("media.window.mismatched", &[("count", &count)]);
        status_line(ui, Sign::Hint, &title);
        page::fold(
            ui,
            "media.mismatched",
            &texts.text("media.window.mismatched_list"),
            false,
            |ui| {
                for file in info.mismatched.iter().take(MOST_LISTED) {
                    let format = file.format.extension().to_uppercase();
                    line(ui, &format!("{}: {format}", visible_line(&file.name)));
                }
                more_ui(ui, info.mismatched_count, info.mismatched.len(), texts);
            },
        );
    }
}

/// The numbers of a description.
fn described_ui(ui: &mut Ui, found: &MediaDescription, texts: &UiTexts) {
    status_line(ui, Sign::Done, &texts.text("media.window.checked_short"));
    let formats: Vec<String> = found
        .formats
        .iter()
        .map(|(format, count)| {
            format!(
                "{}: {}",
                format.extension().to_uppercase(),
                whole(*count, texts)
            )
        })
        .collect();
    page::fact(
        ui,
        &texts.text("media.window.formats"),
        &formats.join(", "),
        false,
    );
    for (key, range) in [
        ("media.window.widths", found.widths),
        ("media.window.heights", found.heights),
    ] {
        if let Some((least, most)) = range {
            let value = texts.format(
                "media.window.pixels",
                &[
                    ("least", &whole(u64::from(least), texts)),
                    ("most", &whole(u64::from(most), texts)),
                ],
            );
            page::fact(ui, &texts.text(key), &value, false);
        }
    }
    for (key, count) in [
        ("media.window.no_label", found.unlabeled),
        ("media.window.duplicates", found.duplicates),
        ("media.window.other_ending", found.mismatched),
    ] {
        page::fact(ui, &texts.text(key), &whole(count, texts), false);
    }
    details_ui(ui, &found.photo_details, texts);
    if found.label_count == 0 {
        return;
    }
    page::subheading(ui, &texts.text("media.window.label_list"));
    for (label, count) in found.labels.iter().take(MOST_LISTED) {
        page::fact(ui, &visible_line(label), &whole(*count, texts), false);
    }
    more_ui(ui, found.label_count, found.labels.len(), texts);
}
