//! Small pieces of drawing the views of the area Start share: headings, notes, chips and
//! the content of message cards.

use super::text::{strong, visible_line};
use crate::UiTexts;
use easylabs_egui_kit::{CardContent, Severity, a11y, theme};
use easylabs_workbench::CoreFailure;
use egui::accesskit::Role as A11yRole;
use egui::{Button, Frame, Label, Response, RichText, Ui};

/// A heading of a section, as a heading for assistive technology.
pub fn section_heading(ui: &mut Ui, text: &str) {
    let gap = theme(ui).metrics().gap_s;
    let shown = RichText::new(text).heading();
    a11y::heading(ui, Label::new(shown).wrap(), text, None);
    ui.add_space(gap);
}

/// A quiet note: a title and, unless it is empty, a line of explanation, as one named group.
pub fn note(ui: &mut Ui, title: &str, hint: &str) {
    let description = (!hint.is_empty()).then_some(hint);
    a11y::named_scope(ui, A11yRole::Group, title, description, |ui| {
        ui.add(Label::new(strong(title)).wrap());
        if let Some(hint) = description {
            ui.add(Label::new(RichText::new(hint).weak()).wrap());
        }
    });
}

/// Something to open as one quiet line: `title`, a button that assistive technology calls
/// `name`, and small below it a `note`, unless that is empty. Gives the button.
pub fn quiet_line(ui: &mut Ui, title: &str, name: &str, note: &str, enabled: bool) -> Response {
    let gap = theme(ui).metrics().gap_xs;
    ui.scope(|ui| {
        // The note belongs to the title above it: closer to it than to the next one.
        ui.spacing_mut().item_spacing.y = gap * 0.5;
        let button = Button::new(strong(title)).frame_when_inactive(false);
        let button = ui.add_enabled(enabled, button);
        a11y::name(ui.ctx(), button.id, name, None);
        if !note.is_empty() {
            below_button(ui, |ui| {
                ui.add(Label::new(RichText::new(note).weak().small()).wrap());
            });
        }
        button
    })
    .inner
}

/// Draws `add` in line with the words of the button above it, which stand in from its edge.
pub fn below_button<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    let inset = ui.spacing().button_padding.x;
    let margin = theme(ui).margin_xy(inset, 0.0);
    Frame::new().inner_margin(margin).show(ui, add).inner
}

/// A message card with every part given.
pub fn card(
    severity: Severity,
    title: String,
    what: String,
    fix: String,
    code: &str,
    technical: String,
    actions: Vec<String>,
) -> CardContent {
    CardContent {
        severity,
        title,
        what,
        why: String::new(),
        fix,
        code: code.to_owned(),
        technical,
        actions,
    }
}

/// A message card for `failure` of the core: the explanation of its code says what, why and
/// what to do; `what` and `fix` stand in for a code without one. The code and the English
/// message of the core stand under the technical details.
pub fn failure_card(
    texts: &UiTexts,
    title: String,
    what: String,
    fix: String,
    failure: &CoreFailure,
    actions: Vec<String>,
) -> CardContent {
    let explained = texts.explained_with(&failure.code, &failure.values());
    let (what, fix) = if explained.known {
        (explained.what, explained.fix)
    } else {
        (what, fix)
    };
    CardContent {
        severity: Severity::Error,
        title,
        what,
        why: explained.why,
        fix,
        code: failure.code.clone(),
        technical: visible_line(&failure.message),
        actions,
    }
}
