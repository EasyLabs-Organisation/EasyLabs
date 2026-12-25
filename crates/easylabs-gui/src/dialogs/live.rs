//! The questions of the window with the real core: closing it, or leaving the project, while
//! runs go on.

use crate::{RunInProject, UiTexts};
use easylabs_egui_kit::fit::{dialog_width, fitted};
use easylabs_egui_kit::{a11y, dialog_frame, primary_button};
use egui::accesskit::Role as A11yRole;
use egui::{Context, Id, Label};

/// What the user answered to closing the window, or the project, while runs go on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CloseRunsAnswer {
    /// No answer yet.
    Open,
    /// Stop the runs, then close.
    Stop,
    /// Do not close.
    Keep,
}

/// The width of these dialogs, if the window has that much.
const WIDTH: f32 = 440.0;

/// What a question about runs says.
struct Question {
    /// What the question is known by between frames.
    id: Id,
    title: String,
    /// What closing means for the runs.
    body: String,
    /// What has to be known besides.
    notes: Vec<String>,
    /// The answer that changes nothing.
    keep: String,
    /// The answer that stops the runs, or lets go of them, and closes.
    stop: String,
}

/// Draws `question`. The answer that changes nothing stands first and has the focus when the
/// question comes up; Escape and a click beside the question give it as well.
fn ask(ctx: &Context, question: &Question) -> CloseRunsAnswer {
    let Question {
        id,
        title,
        body,
        notes,
        keep,
        stop,
    } = question;
    let forward = super::take_forward(ctx, super::run_question_id());
    let mut answer = CloseRunsAnswer::Open;
    let asked = egui::Modal::new(*id).frame(dialog_frame(ctx));
    let modal = asked.show(ctx, |ui| {
        ui.set_max_width(dialog_width(ctx, WIDTH));
        a11y::named_scope(ui, A11yRole::Dialog, title, Some(body), |ui| {
            // With large text the explanation scrolls and the answers stay in view.
            fitted(
                ui,
                "close_runs",
                |ui| {
                    ui.heading(title);
                    ui.add(Label::new(body).wrap());
                    for note in notes {
                        ui.add(Label::new(note).wrap());
                    }
                },
                |ui| {
                    ui.separator();
                    // In a narrow window the answers go on in a new row. Stopping loses
                    // nothing, so it is the filled one, at the end; the safe one stands first.
                    ui.horizontal_wrapped(|ui| {
                        let keep = ui.button(keep);
                        if forward {
                            keep.request_focus();
                        }
                        if keep.clicked() {
                            answer = CloseRunsAnswer::Keep;
                        }
                        if primary_button(ui, stop).clicked() {
                            answer = CloseRunsAnswer::Stop;
                        }
                    });
                },
            );
        });
    });
    if answer == CloseRunsAnswer::Open && modal.should_close() {
        answer = CloseRunsAnswer::Keep;
    }
    answer
}

/// Asks whether the `runs` runs that go on may be stopped so that the window can close. With
/// `away`, one of them computes on another machine, where it goes on. With `update`, a newer
/// version opens then.
pub fn close_runs_ui(
    ctx: &Context,
    texts: &UiTexts,
    runs: u64,
    away: bool,
    update: bool,
) -> CloseRunsAnswer {
    let counted = texts.general().plural("runs", runs, &[]);
    let notes = [
        (away, "train_place.close.others"),
        (update, "train.close.update_note"),
    ];
    let notes = notes.into_iter().filter(|(holds, _)| *holds);
    let question = Question {
        id: Id::unique("easylabs.close_runs"),
        title: texts.text("live.close_title"),
        body: texts.format("live.close_body", &[("runs", counted.as_str())]),
        notes: notes.map(|(_, key)| texts.text(key)).collect(),
        keep: texts.text("live.close_keep"),
        stop: texts.text("live.close_stop"),
    };
    ask(ctx, &question)
}

/// Asks what is to happen to `run`, which goes on in the open project, before that project
/// closes; with `other`, another project opens in its place.
pub fn leave_project_ui(
    ctx: &Context,
    texts: &UiTexts,
    run: &RunInProject,
    other: bool,
) -> CloseRunsAnswer {
    let title = if other {
        "live.project_title_other"
    } else {
        "live.project_title"
    };
    let stop = match (run.away, other) {
        (false, false) => "live.project_stop",
        (false, true) => "live.project_stop_other",
        (true, false) => "live.project_let_go",
        (true, true) => "live.project_let_go_other",
    };
    let question = Question {
        id: Id::unique("easylabs.leave_project"),
        title: texts.text(title),
        body: run.fate.clone(),
        notes: Vec::new(),
        keep: texts.text("live.project_keep"),
        stop: texts.text(stop),
    };
    ask(ctx, &question)
}

/// Says that the runs are being stopped before the window closes. It has no buttons: the
/// window closes by itself once they have stopped.
pub fn stopping_ui(ctx: &Context, texts: &UiTexts) {
    let line = texts.text("live.closing");
    let waiting = egui::Modal::new(Id::unique("easylabs.stopping_runs")).frame(dialog_frame(ctx));
    waiting.show(ctx, |ui| {
        ui.set_max_width(dialog_width(ctx, WIDTH));
        a11y::named_scope(ui, A11yRole::Dialog, &line, None, |ui| {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.add(Label::new(&line).wrap());
            });
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use easylabs_egui_kit::testing::{harness_with_settings, test_settings};
    use easylabs_egui_kit::{TextSize, ThemeSettings};
    use easylabs_i18n::Language;
    use easylabs_theme::{Scale, ThemeKind};
    use egui::accesskit::Role;
    use egui_kittest::kittest::Queryable as _;

    /// Draws a question with large text in a small window, and checks that its `answers` are in
    /// view.
    #[track_caller]
    fn assert_answers_in_view(answers: &[String], mut draw: impl FnMut(&Context)) {
        let settings = ThemeSettings {
            text_size: TextSize::new(200).unwrap(),
            ..test_settings(ThemeKind::Dark, Scale::default())
        };
        let mut harness = harness_with_settings(settings, [480.0, 360.0], (), move |ui, ()| {
            draw(ui.ctx());
        });
        harness.run_steps(4);
        let window = harness.ctx.content_rect();
        for answer in answers {
            let button = harness.get_by_role_and_label(Role::Button, answer).rect();
            assert!(window.contains_rect(button), "{answer} at {button:?}");
        }
    }

    /// Large text makes the question higher than a small window, all the more with a run on
    /// another machine and before an update. The explanation scrolls then, not the answers.
    #[test]
    fn the_answers_stay_in_view_however_long_the_question_is() {
        let texts = UiTexts::new(Language::De).unwrap();
        let answers = ["live.close_keep", "live.close_stop"].map(|key| texts.text(key));
        assert_answers_in_view(&answers, move |ctx| {
            let _ = close_runs_ui(ctx, &texts, 1, true, true);
        });
    }

    #[test]
    fn the_answers_about_a_project_with_a_run_stay_in_view_as_well() {
        let texts = UiTexts::new(Language::De).unwrap();
        let run = RunInProject {
            fate: texts.text("train.close.body_starting").repeat(3),
            away: false,
        };
        let answers = ["live.project_keep", "live.project_stop_other"].map(|key| texts.text(key));
        assert_answers_in_view(&answers, move |ctx| {
            let _ = leave_project_ui(ctx, &texts, &run, true);
        });
    }
}
