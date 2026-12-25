//! One lesson, step by step: at its first step what it is for, at every one where the person
//! stands and the step itself, and below it, always in view, one step back and the one way on.

use super::lessons::{absent_places, missing_titles, numbered_title};
use super::steps::{Answers, StepView, go_button, place_missing, question_ui, task_ui};
use super::store::Ready;
use super::text::{lesson_text, strong};
use super::view::{note, section_heading};
use super::{Act, LessonPlace};
use crate::{AreaContext, UiTexts};
use easylabs_egui_kit::{ActionButton, Icon, a11y, badge, page, quiet_button, theme};
use easylabs_learn::{Lesson, Origin, Step, StepKind};
use easylabs_theme::Role;
use egui::accesskit::Role as A11yRole;
use egui::{Label, RichText, Ui};

/// The lesson at `place` and the index of the step shown, if the lesson is there and open to
/// the person.
pub fn step_at<'a>(ready: &'a Ready, place: &LessonPlace) -> Option<(&'a Lesson, usize)> {
    let lesson = ready.catalog.lesson(&place.lesson)?;
    if ready.catalog.is_locked(&lesson.id, &ready.progress) {
        return None;
    }
    let last = lesson.steps.len().checked_sub(1)?;
    Some((lesson, place.step.min(last)))
}

/// The one button that leads on from a step.
struct WayOn {
    /// The key of its text.
    label: &'static str,
    /// What it does; nothing where no step follows.
    act: Option<Act>,
    /// Whether it is the main action of the page. While a task or a question is open, that is
    /// to do it.
    main: bool,
}

/// The way on from the step at `index` of `lesson`; none once there is nothing left to do. What
/// is only read counts as done with it. An open task or question can be passed over and stays
/// open: at the end, the way on leads back to it.
fn way_on(ready: &Ready, lesson: &Lesson, index: usize) -> Option<WayOn> {
    let main = |label: &'static str, act: Act| {
        Some(WayOn {
            label,
            act: Some(act),
            main: true,
        })
    };
    let step = lesson.steps.get(index)?;
    let last = index + 1 >= lesson.steps.len();
    if ready.progress.is_step_done(&lesson.id, &step.id) {
        if !last {
            return main("lesson.next", Act::Step(index + 1));
        }
        if !ready.progress.is_completed(lesson) {
            return main("lesson.open_step", Act::OpenLesson(lesson.id.clone()));
        }
        let next = ready.catalog.next_lesson(&ready.progress)?;
        return main("lesson.next_lesson", Act::OpenLesson(next.id.clone()));
    }
    match step.kind {
        StepKind::Explain { .. } | StepKind::Terms { .. } => {
            let label = if last { "lesson.finish" } else { "lesson.next" };
            let read = Act::Confirm {
                lesson: lesson.id.clone(),
                step: step.id.clone(),
                next: !last,
            };
            main(label, read)
        }
        StepKind::Task { .. } | StepKind::Question(_) => Some(WayOn {
            label: "lesson.skip",
            act: (!last).then_some(Act::Step(index + 1)),
            main: false,
        }),
    }
}

/// The two buttons below the step at `index` of `lesson`: back, and the one way on. They keep
/// their places from step to step, so that whoever reads on presses the same spot or key.
pub fn step_buttons(
    ui: &mut Ui,
    texts: &UiTexts,
    ready: &Ready,
    lesson: &Lesson,
    index: usize,
    acts: &mut Vec<Act>,
) {
    let back = ActionButton::new(&texts.text("lesson.previous"));
    if ui.add_enabled(index > 0, back).clicked() {
        acts.push(Act::Step(index.saturating_sub(1)));
    }
    let Some(on) = way_on(ready, lesson, index) else {
        return;
    };
    let button = ActionButton::new(&texts.text(on.label));
    let button = if on.main { button.primary() } else { button };
    if ui.add_enabled(on.act.is_some(), button).clicked() {
        acts.extend(on.act);
    }
}

/// Draws the lesson at `place`.
pub fn reader_ui(
    ui: &mut Ui,
    ctx: &AreaContext<'_>,
    ready: &Ready,
    place: &LessonPlace,
    view: &StepView<'_>,
    answers: &mut Answers,
    acts: &mut Vec<Act>,
) {
    let texts = ctx.texts;
    if quiet_button(ui, Icon::Back, &texts.text("start.back_to_overview")).clicked() {
        acts.push(Act::ShowOverview);
    }
    let Some(lesson) = ready.catalog.lesson(&place.lesson) else {
        note(ui, &texts.text("lesson.not_found"), "");
        return;
    };
    let own = lesson.origin == Origin::Own;
    let title = numbered_title(&ready.catalog, lesson, texts);
    ui.horizontal_wrapped(|ui| {
        section_heading(ui, &title);
        if own {
            badge(ui, &texts.text("lessons.own"), Role::Info);
        }
    });
    if own {
        ui.add(Label::new(RichText::new(texts.text("lesson.own_note")).weak()).wrap());
    }
    let missing = missing_titles(ready, lesson, texts);
    if !missing.is_empty() {
        let text = texts.format("lesson.locked", &[("lessons", missing.as_str())]);
        note(ui, &text, "");
        return;
    }
    let total = lesson.steps.len();
    let index = place.step.min(total.saturating_sub(1));
    let Some(step) = lesson.steps.get(index) else {
        return;
    };
    // What the lesson is for stands at its beginning; the steps after it have the room.
    if index == 0 {
        let absent = absent_places(lesson, ctx);
        if !absent.is_empty() {
            let text = texts.format("lesson.preview", &[("places", absent.as_str())]);
            note(ui, &text, "");
        }
        about_ui(ui, ctx, lesson);
    }
    // Only where the person stands. A count of the steps done beside it would sound as if they had
    // missed something.
    let position = step_of(texts, index, total);
    let kit = theme(ui);
    ui.add_space(kit.metrics().gap_s);
    ui.add(Label::new(RichText::new(position.as_str()).weak()).wrap());
    ui.add_space(kit.metrics().gap_s);
    ui.separator();
    a11y::named_scope(ui, A11yRole::Group, &position, None, |ui| {
        step_ui(ui, ctx, ready, lesson, index, step, view, answers, acts);
    });
    if ready.progress.is_completed(lesson) {
        ui.separator();
        note(ui, &texts.text("lesson.finished"), "");
        if quiet_button(ui, Icon::Repeat, &texts.text("lesson.start_over")).clicked() {
            acts.push(Act::StartOver(lesson.id.clone()));
        }
    }
}

/// "Step 2 of 10" for the step at `index`, counted from 0.
pub fn step_of(texts: &UiTexts, index: usize, total: usize) -> String {
    texts.format(
        "lesson.step_of",
        &[
            ("number", (index + 1).to_string().as_str()),
            ("total", total.to_string().as_str()),
        ],
    )
}

/// The goal, what the lesson needs and what one can do afterwards.
fn about_ui(ui: &mut Ui, ctx: &AreaContext<'_>, lesson: &Lesson) {
    let texts = ctx.texts;
    let language = texts.language();
    let untrusted = lesson.origin == Origin::Own;
    ui.add(Label::new(strong(texts.text("lesson.goal"))).wrap());
    lesson_text(ui, lesson.goal.get(language), untrusted);
    page::fold_header(ui, texts.text("lesson.about"))
        .id_salt(("start.about", &lesson.id))
        .default_open(true)
        .show(ui, |ui| {
            ui.add(Label::new(strong(texts.text("lesson.needs"))).wrap());
            lesson_text(ui, lesson.needs.get(language), untrusted);
            if !lesson.outcomes.is_empty() {
                ui.add(Label::new(strong(texts.text("lesson.outcomes"))).wrap());
                for outcome in &lesson.outcomes {
                    lesson_text(ui, &format!("- {}", outcome.get(language)), untrusted);
                }
            }
        });
}

/// The step shown.
#[allow(clippy::too_many_arguments)]
fn step_ui(
    ui: &mut Ui,
    ctx: &AreaContext<'_>,
    ready: &Ready,
    lesson: &Lesson,
    index: usize,
    step: &Step,
    view: &StepView<'_>,
    answers: &mut Answers,
    acts: &mut Vec<Act>,
) {
    let texts = ctx.texts;
    let language = texts.language();
    let untrusted = lesson.origin == Origin::Own;
    let done = ready.progress.is_step_done(&lesson.id, &step.id);
    if let Some(place) = step.place {
        let name = match place.text_key() {
            Some(key) => texts.text(key),
            None => texts.text("lesson.paper"),
        };
        let text = texts.format("lesson.place", &[("place", name.as_str())]);
        ui.add(Label::new(RichText::new(text).weak()).wrap());
        let task = matches!(step.kind, StepKind::Task { .. });
        if !ctx.built.has(place) && !task {
            // A task says it itself, where it would be checked.
            note(ui, &place_missing(ctx, Some(place), false), "");
        }
    }
    match &step.kind {
        StepKind::Explain { text } => {
            lesson_text(ui, text.get(language), untrusted);
            go_button(ui, ctx, step.place, acts);
        }
        StepKind::Terms { text, terms } => {
            if let Some(text) = text {
                lesson_text(ui, text.get(language), untrusted);
            }
            ui.add(Label::new(strong(texts.text("lesson.terms_intro"))).wrap());
            for id in terms {
                let Some(term) = ready.catalog.term(id, language) else {
                    continue;
                };
                ui.push_id(("term", id), |ui| {
                    ui.add(Label::new(strong(term.term)).wrap());
                    ui.add(Label::new(term.summary).wrap());
                    let label = texts.format("lesson.term_open", &[("term", term.term)]);
                    if ui.button(label).clicked() {
                        acts.push(Act::OpenGlossary {
                            entry: Some(id.clone()),
                            back: Some(LessonPlace {
                                lesson: lesson.id.clone(),
                                step: index,
                            }),
                        });
                    }
                });
                ui.add_space(theme(ui).metrics().gap_s);
            }
            go_button(ui, ctx, step.place, acts);
        }
        StepKind::Task { text, condition } => {
            lesson_text(ui, text.get(language), untrusted);
            task_ui(
                ui, ctx, ready, lesson, step, condition, step.place, view, acts,
            );
        }
        StepKind::Question(question) => {
            question_ui(
                ui, ctx, lesson, step, question, done, answers, untrusted, acts,
            );
        }
    }
}
