//! The question before the window closes while an area does work that closing breaks off.

use super::question_width;
use easylabs_egui_kit::fit::fitted;
use easylabs_egui_kit::{a11y, dialog_frame};
use egui::accesskit::Role;
use egui::{Context, Id, Label, Ui};

/// What the question says.
pub(crate) struct BreakOff {
    /// What the question is known by between frames.
    pub(crate) id: Id,
    /// What is asked.
    pub(crate) title: String,
    /// What goes on, a line for each.
    pub(crate) lines: Vec<String>,
    /// What closing means for it.
    pub(crate) note: String,
    /// The button that keeps the window, the safe answer.
    pub(crate) keep: String,
    /// The button that breaks the work off and closes.
    pub(crate) stop: String,
}

/// Draws the question; with `focus`, the safe answer takes the keyboard focus. `Some(true)`
/// breaks off and closes, `Some(false)` keeps the window; Escape and a click beside the
/// question keep it too.
pub(crate) fn break_off_ui(window: &Context, question: &BreakOff, focus: bool) -> Option<bool> {
    let BreakOff {
        id,
        title,
        lines,
        note,
        keep,
        stop,
    } = question;
    let spoken = format!("{}. {note}", lines.join(", "));
    let paragraph = |ui: &mut Ui, text: &str| {
        ui.add(Label::new(text).wrap());
    };
    let mut answer = None;
    let asked = egui::Modal::new(*id).frame(dialog_frame(window));
    let modal = asked.show(window, |ui| {
        ui.set_max_width(question_width(window));
        a11y::named_scope(ui, Role::Dialog, title, Some(&spoken), |ui| {
            // With large text the explanation scrolls and the answers stay in view.
            fitted(
                ui,
                "break_off",
                |ui| {
                    ui.heading(title);
                    for line in lines {
                        paragraph(ui, line);
                    }
                    paragraph(ui, note);
                },
                |ui| {
                    ui.separator();
                    ui.horizontal_wrapped(|ui| {
                        let keep = ui.button(keep.as_str());
                        if focus {
                            keep.request_focus();
                        }
                        if keep.clicked() {
                            answer = Some(false);
                        }
                        if ui.button(stop.as_str()).clicked() {
                            answer = Some(true);
                        }
                    });
                },
            );
        });
    });
    if answer.is_none() && modal.should_close() {
        answer = Some(false);
    }
    answer
}

#[cfg(test)]
mod tests {
    use super::*;
    use easylabs_egui_kit::testing::harness_with_theme;
    use easylabs_theme::{Scale, ThemeKind};
    use egui_kittest::kittest::Queryable as _;

    /// Large text makes the question longer than a small window is high. The explanation scrolls
    /// then, not the buttons.
    #[test]
    fn the_answers_stay_in_view_however_long_the_question_is() {
        let question = BreakOff {
            id: Id::unique("test.break_off"),
            title: "Close?".to_owned(),
            lines: vec!["Copying the files".to_owned()],
            note: "The old folder stays exactly as it is. ".repeat(40),
            keep: "Keep".to_owned(),
            stop: "Stop".to_owned(),
        };
        let mut harness = harness_with_theme(
            ThemeKind::Dark,
            Scale::default(),
            [480.0, 360.0],
            (),
            move |ui, ()| {
                let _ = break_off_ui(ui.ctx(), &question, false);
            },
        );
        harness.run_steps(4);
        let window = harness.ctx.content_rect();
        for answer in ["Keep", "Stop"] {
            let button = harness.get_by_role_and_label(Role::Button, answer).rect();
            assert!(window.contains_rect(button), "{answer} at {button:?}");
        }
    }
}
