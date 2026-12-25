//! The questions of the area Train: may this run use the free profile, is the machine of a run
//! still the one the run was sent to, is a run given up on its machine, and may the window close
//! while a run goes on. All are drawn over the window wherever the area is, can be answered with
//! the keyboard alone, and start with the focus on the careful answer.

use super::source::ConsentSubject;
use super::state::{Closing, StopKind, TrainState};
use super::text;
use crate::dialogs::{run_question_id, take_forward};
use crate::names::ListedRuns;
use crate::{AreaContext, ShellRequest, UiTexts};
use easylabs_egui_kit::fit::{dialog_width, fitted};
use easylabs_egui_kit::{a11y, dialog_frame, primary_button};
use egui::accesskit::Role as A11yRole;
use egui::{Context, Id, Label, Response, RichText, Ui};

/// The widest a question is drawn.
const WIDTH: f32 = 460.0;

/// Draws the question that is open, if any, and acts on the answer.
pub(super) fn dialogs_ui(window: &Context, state: &mut TrainState, ctx: &mut AreaContext<'_>) {
    let project = ctx
        .state
        .project
        .as_ref()
        .map(|session| text::visible_line(&session.info.file.name))
        .unwrap_or_default();
    let machine = state.parts.place.machine().map(text::visible_line);
    let answer = state.confirm.as_ref().and_then(|subject| {
        // A run that goes on does so on this computer.
        let is_new = matches!(subject, ConsentSubject::NewRun(_));
        let machine = machine.as_deref().filter(|_| is_new);
        confirm_free_ui(window, ctx.texts, subject, &state.names, &project, machine)
    });
    if let Some(yes) = answer {
        state.answer_confirm(yes, ctx);
    }
    let answer = state.give_up.as_ref().and_then(|run| {
        let machine = state
            .place_of(run)
            .map(|place| text::machine(place, ctx.texts))
            .unwrap_or_default();
        let run = state.names.name(run.as_str(), ctx.texts);
        give_up_ui(window, ctx.texts, &run, &machine)
    });
    if let Some(yes) = answer {
        state.answer_give_up(yes, ctx);
    }
    let answer = state.same_machine.as_ref().and_then(|asked| {
        let machine = state
            .place_of(&asked.run)
            .map(|place| text::machine(place, ctx.texts))
            .unwrap_or_default();
        let run = state.names.name(asked.run.as_str(), ctx.texts);
        same_machine_ui(window, ctx.texts, &run, &machine)
    });
    if let Some(yes) = answer {
        state.answer_same_machine(yes, ctx);
    }
    match state.closing {
        Closing::Asking => match close_ui(window, ctx.texts, state, ctx.update_follows) {
            Some(true) => {
                state.closing = Closing::Stopping;
                state.stop(StopKind::Close, ctx);
            }
            Some(false) => state.closing = Closing::Open,
            None => {}
        },
        Closing::Stopping => {
            if stopping_ui(window, ctx.texts, state.goes_on_at().is_some()) {
                state.closing = Closing::Released;
                ctx.request(ShellRequest::CloseWindow);
            }
        }
        Closing::Open | Closing::Released => {}
    }
}

/// Gives the focus to `response` the first time the question `flag` is drawn, and again when
/// something met the question while it waited.
fn focus_once(ui: &Ui, flag: Id, response: &Response) {
    let first = ui.data_mut(|data| {
        let seen = data.get_temp::<bool>(flag).unwrap_or(false);
        data.insert_temp(flag, true);
        !seen
    });
    let forward = take_forward(ui.ctx(), run_question_id());
    if first || forward {
        response.request_focus();
    }
}

/// Forgets that the question `flag` was drawn, so it takes the focus again next time.
fn forget(window: &Context, flag: Id) {
    window.data_mut(|data| data.remove::<bool>(flag));
}

/// A paragraph of a question.
fn paragraph(ui: &mut Ui, text: &str) {
    ui.add(Label::new(text).wrap());
}

/// The question whether a run, on `machine` if it is not this computer, may use the free
/// profile. `Some(true)` only for the explicit "yes"; Escape and a click beside it say no.
fn confirm_free_ui(
    window: &Context,
    texts: &UiTexts,
    subject: &ConsentSubject,
    names: &ListedRuns,
    project: &str,
    machine: Option<&str>,
) -> Option<bool> {
    let flag = Id::unique("easylabs.train.confirm_free.focus");
    let title = texts.text("train.confirm_free.title");
    let scope = match subject {
        ConsentSubject::NewRun(_) => {
            texts.format("train.confirm_free.scope_new", &[("project", project)])
        }
        ConsentSubject::Resume(run) => {
            let run = names.name_in_sentence(run.as_str(), texts);
            texts.format(
                "train.confirm_free.scope_resume",
                &[("run", &run), ("project", project)],
            )
        }
    };
    let mut answer = None;
    let asked = egui::Modal::new(Id::unique("easylabs.train.confirm_free"));
    let modal = asked.frame(dialog_frame(window)).show(window, |ui| {
        ui.set_max_width(dialog_width(window, WIDTH));
        a11y::named_scope(ui, A11yRole::Dialog, &title, Some(&scope), |ui| {
            // With large text the explanation scrolls and the answers stay in view.
            fitted(
                ui,
                "train.confirm_free",
                |ui| {
                    ui.heading(&title);
                    paragraph(ui, &texts.text("train.confirm_free.body"));
                    paragraph(ui, &texts.text("profile_note.cap"));
                    if let Some(machine) = machine {
                        let line =
                            texts.format("train_place.confirm_free", &[("machine", machine)]);
                        paragraph(ui, &line);
                    }
                    ui.add(Label::new(RichText::new(&scope).strong()).wrap());
                },
                |ui| {
                    ui.separator();
                    ui.horizontal_wrapped(|ui| {
                        let refuse = ui.button(texts.text("train.confirm_free.refuse"));
                        focus_once(ui, flag, &refuse);
                        if refuse.clicked() {
                            answer = Some(false);
                        }
                        if ui.button(texts.text("train.confirm_free.accept")).clicked() {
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
    if answer.is_some() {
        forget(window, flag);
    }
    answer
}

/// The question whether to give `run` up on `machine`. It says first what can be lost;
/// Escape and a click beside it keep the run as it is.
fn give_up_ui(window: &Context, texts: &UiTexts, run: &str, machine: &str) -> Option<bool> {
    let line = |key: &str| texts.format(key, &[("run", run), ("machine", machine)]);
    place_question(
        window,
        "easylabs.train.give_up",
        &line("train_place.give_up_question.title"),
        &[
            line("train_place.give_up_question.lost"),
            line("train_place.give_up_question.there"),
            line("train_place.give_up_question.after"),
        ],
        &texts.text("train_place.give_up_question.keep"),
        &texts.text("train_place.give_up_question.accept"),
    )
}

/// The question whether `machine`, which has another connection now than when `run` was sent
/// there, is still the same machine. Escape and a click beside it connect to nothing.
fn same_machine_ui(window: &Context, texts: &UiTexts, run: &str, machine: &str) -> Option<bool> {
    let line = |key: &str| texts.format(key, &[("run", run), ("machine", machine)]);
    place_question(
        window,
        "easylabs.train.same_machine",
        &line("train_place.same_machine_question.title"),
        &[
            line("train_place.same_machine_question.moved"),
            line("train_place.same_machine_question.look"),
            line("train_place.same_machine_question.copy"),
        ],
        &texts.text("train_place.same_machine_question.refuse"),
        &texts.text("train_place.same_machine_question.accept"),
    )
}

/// The question `title` about a run on another machine, with `lines` that explain it. `careful`
/// is the answer that changes nothing: it has the focus, and Escape and a click beside the
/// question give it. `Some(true)` only for `accept`.
fn place_question(
    window: &Context,
    name: &str,
    title: &str,
    lines: &[String],
    careful: &str,
    accept: &str,
) -> Option<bool> {
    let flag = Id::unique((name, "focus"));
    let about = lines.first().map(String::as_str);
    let mut answer = None;
    let asked = egui::Modal::new(Id::unique(name));
    let modal = asked.frame(dialog_frame(window)).show(window, |ui| {
        ui.set_max_width(dialog_width(window, WIDTH));
        a11y::named_scope(ui, A11yRole::Dialog, title, about, |ui| {
            // With large text the explanation scrolls and the answers stay in view.
            fitted(
                ui,
                name,
                |ui| {
                    ui.heading(title);
                    for line in lines {
                        paragraph(ui, line);
                    }
                },
                |ui| {
                    ui.separator();
                    ui.horizontal_wrapped(|ui| {
                        let refuse = ui.button(careful);
                        focus_once(ui, flag, &refuse);
                        if refuse.clicked() {
                            answer = Some(false);
                        }
                        if ui.button(accept).clicked() {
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
    if answer.is_some() {
        forget(window, flag);
    }
    answer
}

/// What becomes of the run that goes on or is being started when its window or its project
/// closes.
pub(super) fn fate_of_run(texts: &UiTexts, state: &TrainState) -> String {
    let (run, checkpoint) = state.job.as_ref().map_or((String::new(), None), |job| {
        let run = state.names.name_in_sentence(job.run.as_str(), texts);
        (run, job.live.checkpoint())
    });
    // A run on another machine does not need this window.
    match (state.goes_on_at().map(text::visible_line), checkpoint) {
        (Some(machine), _) => texts.format("train_place.close.body", &[("machine", &machine)]),
        _ if state.job.is_none() => texts.text("train.close.body_starting"),
        (None, Some(_)) => texts.format("train.close.body_checkpoint", &[("run", &run)]),
        (None, None) => texts.format("train.close.body_no_checkpoint", &[("run", &run)]),
    }
}

/// The question before the window closes while a run goes on: `Some(true)` stops the run
/// and closes, `Some(false)` keeps the window. With `update` a newer version opens then.
fn close_ui(window: &Context, texts: &UiTexts, state: &TrainState, update: bool) -> Option<bool> {
    let flag = Id::unique("easylabs.train.close.focus");
    let title = texts.text("train.close.title");
    let away = state.goes_on_at().is_some();
    let body = fate_of_run(texts, state);
    let mut answer = None;
    let asked = egui::Modal::new(Id::unique("easylabs.train.close"));
    let modal = asked.frame(dialog_frame(window)).show(window, |ui| {
        ui.set_max_width(dialog_width(window, WIDTH));
        a11y::named_scope(ui, A11yRole::Dialog, &title, Some(&body), |ui| {
            // With large text the explanation scrolls and the answers stay in view.
            fitted(
                ui,
                "train.close",
                |ui| {
                    ui.heading(&title);
                    paragraph(ui, &body);
                    if !away {
                        paragraph(ui, &texts.text("train.close.wait_note"));
                    }
                    // A run that has not started has nothing to go on with.
                    if update && !away && state.job.is_some() {
                        paragraph(ui, &texts.text("train.close.update_note"));
                    }
                },
                |ui| {
                    ui.separator();
                    ui.horizontal_wrapped(|ui| {
                        let keep = ui.button(texts.text("train.close.keep"));
                        focus_once(ui, flag, &keep);
                        if keep.clicked() {
                            answer = Some(false);
                        }
                        let close = if away {
                            "train_place.close.let_go"
                        } else {
                            "train.close.stop_and_close"
                        };
                        if primary_button(ui, &texts.text(close)).clicked() {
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
    if answer.is_some() {
        forget(window, flag);
    }
    answer
}

/// What the window shows while the run stops, or is let go of on another machine (`away`),
/// before it closes; `true` if the user wants to close without waiting.
fn stopping_ui(window: &Context, texts: &UiTexts, away: bool) -> bool {
    let (title, body) = if away {
        ("train_place.letting_go", "train_place.close.waiting")
    } else {
        ("train.close.stopping_title", "train.close.stopping_body")
    };
    let title = texts.text(title);
    let body = texts.text(body);
    let mut now = false;
    let waiting = egui::Modal::new(Id::unique("easylabs.train.stopping"));
    waiting.frame(dialog_frame(window)).show(window, |ui| {
        ui.set_max_width(dialog_width(window, WIDTH));
        a11y::named_scope(ui, A11yRole::Dialog, &title, Some(&body), |ui| {
            fitted(
                ui,
                "train.stopping",
                |ui| {
                    ui.heading(&title);
                    paragraph(ui, &body);
                },
                |ui| {
                    ui.separator();
                    if ui.button(texts.text("train.close.close_now")).clicked() {
                        now = true;
                    }
                },
            );
        });
    });
    now
}
