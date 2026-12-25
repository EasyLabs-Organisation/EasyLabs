//! Small pieces of drawing the panes of the area Data share: headings, notes, sizes, rows
//! with a control, the state of a split and message cards for failures.

use super::safe_text::{visible, visible_line};
use crate::areas::size::size;
use crate::{AreaContext, UiTexts};
use easylabs_egui_kit::theme::proportions::FACT_TWO_COLUMNS;
use easylabs_egui_kit::{CardContent, Severity, Sign, a11y, page, theme};
use easylabs_i18n::Language;
use easylabs_ir::{DatasetManifest, IdentifierFault, check_file_identifier};
use easylabs_theme::Role;
use easylabs_workbench::{
    Arrangement, CoreFailure, EvaluationChoice, Msg, SplitIntegrity, TRAINING_PART,
    diagnostic_texts, present,
};
use egui::accesskit::Role as A11yRole;
use egui::{Align, Label, Layout, RichText, Ui, vec2};

/// A quiet note: a title and a line of explanation, as one named group.
pub fn note(ui: &mut Ui, title: &str, hint: &str) {
    a11y::named_scope(ui, A11yRole::Group, title, Some(hint), |ui| {
        ui.add(Label::new(RichText::new(title).strong()).wrap());
        ui.add(Label::new(RichText::new(hint).weak()).wrap());
    });
}

/// One row of a list of facts, like [`page::fact_row`], whose value is a control or a chip: the
/// row is as high as a control, and the name stands beside the middle of the value. Beside a
/// text both start at the top of the row, which would put the name above the middle here.
pub fn control_row<R>(
    ui: &mut Ui,
    name_width: f32,
    name: &str,
    add: impl FnOnce(&mut Ui) -> R,
) -> R {
    if ui.available_width() < name_width * FACT_TWO_COLUMNS {
        return page::fact_row(ui, name_width, name, add);
    }
    let kit = theme(ui);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = kit.metrics().gap_m;
        let cell = vec2(name_width, ui.spacing().interact_size.y);
        ui.allocate_ui_with_layout(cell, Layout::left_to_right(Align::Center), |ui| {
            ui.set_width(name_width);
            let name = RichText::new(name).color(kit.color(Role::TextMuted));
            ui.add(Label::new(name).wrap().selectable(false));
        });
        add(ui)
    })
    .inner
}

/// What the window calls the dataset of `manifest`: its title, if it has one. Experts read its
/// name, which is what files and commands call it. It comes from a file: callers write out what
/// is hidden in it.
pub fn dataset_label(manifest: &DatasetManifest, arrangement: Arrangement) -> &str {
    let title = manifest.title.as_deref();
    title
        .filter(|_| arrangement == Arrangement::Simple)
        .unwrap_or(&manifest.name)
}

/// The size of a file in words a person reads. The few bytes of a very small one are written
/// out as a word.
pub fn size_text(bytes: u64, texts: &UiTexts) -> String {
    if bytes < 1024 {
        return texts.format("data.size.bytes", &[("value", &bytes.to_string())]);
    }
    size(bytes, texts.language())
}

/// What the part `name` of a dataset is for, in words. A part with a name of its own is called
/// by it.
pub fn part_label(name: &str, texts: &UiTexts) -> String {
    match name {
        TRAINING_PART => texts.text("data.part.learn"),
        EvaluationChoice::HELD_OUT => texts.text("data.part.check"),
        other => visible_line(other),
    }
}

/// The name the part `name` has in the files and on the command line, for experts, where
/// [`part_label`] says something else.
pub fn part_in_files(name: &str, expert: bool) -> Option<String> {
    let has_words = matches!(name, TRAINING_PART | EvaluationChoice::HELD_OUT);
    (expert && has_words).then(|| visible_line(name))
}

/// What the part `name` is called where only one plain text can stand, as in a list to choose
/// from: experts read its name in the files in brackets behind it.
pub fn part_choice(name: &str, expert: bool, texts: &UiTexts) -> String {
    let label = part_label(name, texts);
    match part_in_files(name, expert) {
        Some(in_files) => format!("{label} ({in_files})"),
        None => label,
    }
}

/// Draws what `add` says of the part `name`, and for experts its name in the files small behind
/// it.
pub fn with_part_in_files(ui: &mut Ui, name: &str, expert: bool, add: impl FnOnce(&mut Ui)) {
    let Some(in_files) = part_in_files(name, expert) else {
        add(ui);
        return;
    };
    page::text_row(ui, |ui| {
        add(ui);
        ui.add(Label::new(RichText::new(in_files).small().weak()));
    });
}

/// One fact about the part `name`: what it is for, and `value`.
pub fn part_fact(ui: &mut Ui, name: &str, value: &str, expert: bool, texts: &UiTexts) {
    let label = format!("{}:", part_label(name, texts));
    let said = match part_in_files(name, expert) {
        Some(in_files) => format!("{label} {value} ({in_files})"),
        None => format!("{label} {value}"),
    };
    a11y::named_scope(ui, A11yRole::Group, &said, None, |ui| {
        with_part_in_files(ui, name, expert, |ui| {
            page::text_row(ui, |ui| {
                let color = theme(ui).color(Role::TextMuted);
                ui.add(Label::new(RichText::new(label).color(color)).selectable(false));
                ui.add(Label::new(value).wrap());
            });
        });
    });
}

/// How bad a state of a split is: the larger, the worse.
pub fn severity_of(integrity: &SplitIntegrity) -> u8 {
    match integrity {
        SplitIntegrity::Verified => 0,
        SplitIntegrity::NotChecked => 1,
        SplitIntegrity::Changed { .. } => 2,
        SplitIntegrity::Missing => 3,
    }
}

/// The state of a split as a short text, and the colour of that text: the colour of its
/// sign, so that the state never rests on colour alone. A split not checked yet is quiet.
pub fn integrity_label(integrity: &SplitIntegrity, texts: &UiTexts) -> (String, Role) {
    let key = match integrity {
        SplitIntegrity::Verified => "data.integrity.verified",
        SplitIntegrity::NotChecked => "data.integrity.not_checked",
        SplitIntegrity::Changed { .. } => "data.integrity.changed",
        SplitIntegrity::Missing => "data.integrity.missing",
    };
    let role = match integrity {
        SplitIntegrity::NotChecked => Role::TextMuted,
        _ => integrity_sign(integrity).role(),
    };
    (texts.text(key), role)
}

/// The sign of a state of a split: its form says the same as its colour and its words.
pub fn integrity_sign(integrity: &SplitIntegrity) -> Sign {
    match integrity {
        SplitIntegrity::Verified => Sign::Done,
        SplitIntegrity::NotChecked => Sign::Hint,
        SplitIntegrity::Changed { .. } => Sign::Attention,
        SplitIntegrity::Missing => Sign::Problem,
    }
}

/// Draws the state of a split as a small framed chip with its sign.
pub fn integrity_ui(ui: &mut Ui, integrity: &SplitIntegrity, texts: &UiTexts) {
    let (text, role) = integrity_label(integrity, texts);
    page::chip(ui, Some(integrity_sign(integrity)), &text, role);
}

/// A whole number with its digits in groups of three, in the way of the language of the
/// window: `1,234` or `1.234`.
pub fn whole(count: u64, texts: &UiTexts) -> String {
    let separator = match texts.language() {
        Language::En => ',',
        Language::De => '.',
    };
    let digits = count.to_string();
    let mut grouped = String::with_capacity(digits.len() + digits.len() / 3);
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            grouped.push(separator);
        }
        grouped.push(digit);
    }
    grouped
}

/// `name`, with a number after it if that name is `taken`.
pub fn free_name(name: String, taken: impl Fn(&str) -> bool) -> String {
    if !taken(&name) {
        return name;
    }
    (2_u32..)
        .map(|number| format!("{name}_{number}"))
        .find(|numbered| !taken(numbered))
        .unwrap_or(name)
}

/// Why a new dataset of the project cannot have `name`, which another one has already if it
/// is `taken`; none if it can.
pub fn name_problem(name: &str, taken: bool, ctx: &AreaContext<'_>) -> Option<String> {
    let texts = ctx.texts;
    let most = ctx.state.project.as_ref().map_or(usize::MAX, |session| {
        session.info.limits.graph.max_identifier_bytes
    });
    match check_file_identifier(name, most) {
        Ok(()) if taken => Some(texts.text("media.window.name_taken")),
        Ok(()) => None,
        Err(IdentifierFault::Empty) => Some(texts.text("media.window.name_empty")),
        Err(IdentifierFault::TooLong { maximum, .. }) => {
            Some(texts.format("media.window.name_long", &[("most", &maximum.to_string())]))
        }
        Err(_) => Some(texts.text("media.window.name_letters")),
    }
}

/// A message card for `failure`: what happened, why and what to do in the words of
/// EasyLabs, the code, and the message of the core under the technical details. The
/// message may quote a file, so its hidden characters are written out.
pub fn failure_card(
    failure: &CoreFailure,
    title: String,
    texts: &UiTexts,
    actions: Vec<String>,
) -> CardContent {
    let presented = present(failure);
    // The general message of a code without an explanation lives in the texts of the
    // diagnostics, which hold those of EasyLabs as well.
    let diagnostics = diagnostic_texts()
        .ok()
        .map(|all| all.translator(texts.language()));
    let render = |message: &Msg| match &diagnostics {
        Some(translator) => message.render(translator),
        None => texts.msg(message),
    };
    CardContent {
        severity: Severity::Error,
        title,
        what: render(&presented.what),
        why: render(&presented.why),
        fix: render(&presented.fix),
        code: presented.code,
        technical: visible(&presented.technical),
        actions,
    }
}
