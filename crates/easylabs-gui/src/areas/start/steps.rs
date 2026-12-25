//! The two steps of a lesson that ask something of the person: a task to do in the window,
//! checked where the window can tell, and a question with a reason for every answer.

use super::facts::{Support, WindowFacts, support};
use super::recent::open_button;
use super::store::Ready;
use super::text::{lesson_text, plain, strong, visible, visible_line};
use super::{Act, NEW_COMMAND};
use crate::{AreaContext, ShellRequest, UiTexts};
use easylabs_egui_kit::{ActionButton, Icon, Sign, a11y, page, quiet_button, status_line, theme};
use easylabs_learn::{
    Answer, Condition, ConditionStatus, Grade, Lesson, Opened, Origin, Place, Question, Step, Text,
};
use easylabs_theme::Role;
use easylabs_workbench::{ActionId, ActionRegistry, Area};
use egui::accesskit::Role as A11yRole;
use egui::{Label, RichText, Ui, UiBuilder};
use std::collections::BTreeSet;

/// What a task step needs to know of the window.
pub struct StepView<'a> {
    /// What the window can tell the conditions.
    pub facts: &'a WindowFacts,
    /// The commands whose running the window sees.
    pub observed: &'a [&'a str],
    /// Whether a project is open.
    pub project_open: bool,
    /// Whether a task that needs a project offers to open one: the list of the projects, which
    /// has the button for it, is not in view.
    pub offers_open: bool,
    /// The actions of the window, to offer the one a task asks for.
    pub registry: Option<&'a ActionRegistry>,
    /// Whether the area has templates to make a project from.
    pub can_make_projects: bool,
    /// Whether the last one could not be made: a card above the step says so and has the main
    /// action then.
    pub not_made: bool,
    /// What the window showed when the step shown was opened, if it is a task: the task
    /// counts only what was done since.
    pub opened: Option<&'a Opened>,
    /// Whether the core could not count the runs of the open project: a task that needs
    /// the count says so instead of checking on.
    pub count_failed: bool,
}

/// The answers chosen for the question shown, and how they were graded.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Answers {
    /// The lesson and step of the question.
    pub key: Option<(String, String)>,
    /// The answers chosen, counted from 0.
    pub chosen: BTreeSet<usize>,
    /// How the last choice was graded.
    pub grade: Option<Grade>,
}

impl Answers {
    /// The answers of the question `step` of `lesson`; those of another question are
    /// forgotten.
    fn of(&mut self, lesson: &str, step: &str) -> &mut Self {
        let key = (lesson.to_owned(), step.to_owned());
        if self.key.as_ref() != Some(&key) {
            *self = Self {
                key: Some(key),
                ..Self::default()
            };
        }
        self
    }
}

/// The action that brings the person to `place`, if it is another place than Start.
fn place_action(place: Place) -> Option<ActionId> {
    match place {
        Place::Design => Some(ActionId::GoTo(Area::Design)),
        Place::Data => Some(ActionId::GoTo(Area::Data)),
        Place::Train => Some(ActionId::GoTo(Area::Train)),
        Place::Compare => Some(ActionId::GoTo(Area::Compare)),
        Place::Library => Some(ActionId::GoTo(Area::Library)),
        Place::TryOut => Some(ActionId::OpenTryOut),
        Place::Start | Place::Paper => None,
    }
}

/// The label and the action of the button that leads to `place`, if it is another place than
/// Start.
fn way_to(texts: &UiTexts, place: Place) -> Option<(String, ActionId)> {
    let action = place_action(place)?;
    let label = if place == Place::TryOut {
        texts.text("lesson.open_try_out")
    } else {
        let name = place
            .text_key()
            .map(|key| texts.text(key))
            .unwrap_or_default();
        texts.format("lesson.go_to", &[("place", name.as_str())])
    };
    Some((label, action))
}

/// The button that leads to `place`, for a step to read, if this version has the place.
pub fn go_button(ui: &mut Ui, ctx: &AreaContext<'_>, place: Option<Place>, acts: &mut Vec<Act>) {
    if let Some(place) = place
        && ctx.built.has(place)
        && let Some((label, action)) = way_to(ctx.texts, place)
        && ui.button(label).clicked()
    {
        acts.push(Act::Shell(ShellRequest::Run(action)));
    }
}

/// The lesson that takes the project a person has already: whoever follows the first step of
/// the overview has made one before opening it.
const TAKES_OPEN_PROJECT: &str = "first-model";

/// Whether `lesson` takes the project a person has already ([`TAKES_OPEN_PROJECT`]).
fn takes_open_project(lesson: &Lesson) -> bool {
    lesson.id == TAKES_OPEN_PROJECT && lesson.origin == Origin::BuiltIn
}

/// Whether an open project is what a task of `lesson` at `place` waits for: for every one except
/// on paper, and except the one to make a new project where the lesson takes no other.
fn waits_for_project(lesson: &Lesson, condition: &Condition, place: Option<Place>) -> bool {
    let makes_one =
        matches!(condition, Condition::CommandRan { command } if command == NEW_COMMAND);
    place != Some(Place::Paper) && (!makes_one || takes_open_project(lesson))
}

/// What a task of the first lesson says when the open project would do for it; none if it
/// would not, and for every other lesson.
fn open_project_offer(
    ctx: &AreaContext<'_>,
    lesson: &Lesson,
    condition: &Condition,
    facts: &WindowFacts,
) -> Option<String> {
    let project = ctx.state.project.as_ref()?;
    if !takes_open_project(lesson)
        || condition.evaluate(&facts.with_open_project()) != ConditionStatus::Met
    {
        return None;
    }
    let key = match condition {
        Condition::RunsFinished { .. } => "lesson.open_project_runs",
        _ => "lesson.open_project",
    };
    let name = visible_line(&project.info.file.name);
    Some(ctx.texts.format(key, &[("project", name.as_str())]))
}

/// The action that runs `command` on the command line, if the window has one.
fn command_action(registry: &ActionRegistry, command: &str) -> Option<ActionId> {
    registry
        .specs()
        .iter()
        .find(|spec| spec.cli.is_some_and(|cli| cli.command == command))
        .map(|spec| spec.id)
}

/// A task: whether it is done, what does it, and the ways to check or tick it off. While it is
/// open, the first button that does what it asks for is the main action of the page.
#[allow(clippy::too_many_arguments)]
pub fn task_ui(
    ui: &mut Ui,
    ctx: &AreaContext<'_>,
    ready: &Ready,
    lesson: &Lesson,
    step: &Step,
    condition: &Condition,
    place: Option<Place>,
    view: &StepView<'_>,
    acts: &mut Vec<Act>,
) {
    let texts = ctx.texts;
    let kit = theme(ui);
    ui.add_space(kit.metrics().gap_s);
    let support = support(
        condition,
        place,
        &ctx.built,
        view.project_open,
        view.observed,
    );
    let mut offered = Vec::new();
    if support == Support::PlaceMissing {
        // Nothing leads to a place that is not there yet.
    } else if let Some((label, action)) = place.and_then(|place| way_to(texts, place)) {
        offered.push((label, Act::Shell(ShellRequest::Run(action))));
    }
    if let (Condition::CommandRan { command }, Some(registry)) = (condition, view.registry)
        && support != Support::PlaceMissing
        && let Some(action) = command_action(registry, command)
        && (action != ActionId::NewProject || view.can_make_projects)
    {
        offered.push(if action == ActionId::NewProject {
            (texts.text("lesson.make_model"), Act::MakeModel)
        } else {
            let title = action.title().render(texts.actions());
            (
                texts.format("lesson.run_command", &[("action", title.as_str())]),
                Act::Shell(ShellRequest::Run(action)),
            )
        });
    }

    let key = (lesson.id.clone(), step.id.clone());
    let done = ready.progress.is_step_done(&lesson.id, &step.id);
    let mut can_take = false;
    let (status, sign) = if done && ready.by_hand.contains(&key) {
        (texts.text("lesson.done_by_hand"), Some(Sign::Done))
    } else if done {
        (texts.text("lesson.met"), Some(Sign::Done))
    } else {
        match support {
            // Only what was done since the step was opened counts.
            Support::Checkable => match view.opened.map_or(ConditionStatus::Unknown, |opened| {
                condition.evaluate_since(view.facts, opened)
            }) {
                ConditionStatus::Met => {
                    acts.push(Act::Record {
                        lesson: lesson.id.clone(),
                        step: step.id.clone(),
                    });
                    (texts.text("lesson.met"), Some(Sign::Done))
                }
                ConditionStatus::NotMet => {
                    let offer = open_project_offer(ctx, lesson, condition, view.facts);
                    can_take = offer.is_some();
                    let text = offer.unwrap_or_else(|| not_met(ctx, condition, view.facts));
                    // A task that waits to be done is nothing to be warned of.
                    (text, Some(Sign::Hint))
                }
                // Only the count of runs is asked for in the background; it failed.
                ConditionStatus::Unknown if view.count_failed => {
                    (texts.text("lesson.count_failed"), Some(Sign::Attention))
                }
                ConditionStatus::Unknown => {
                    acts.push(Act::CountRuns { again: false });
                    (texts.text("lesson.checking"), None)
                }
            },
            Support::PlaceMissing => (place_missing(ctx, place, true), Some(Sign::Hint)),
            Support::NeedsProject => (texts.text("lesson.needs_project"), Some(Sign::Hint)),
            Support::NotYet => (texts.text("lesson.cannot_check"), Some(Sign::Hint)),
        }
    };
    a11y::named_scope(ui, A11yRole::Status, &status, None, |ui| match sign {
        Some(sign) => {
            status_line(ui, sign, &status);
        }
        None => {
            ui.add(Label::new(RichText::new(&status).color(kit.color(Role::TextMuted))).wrap());
        }
    });
    if done && offered.is_empty() {
        return;
    }
    if can_take {
        let take = Act::TakeProject {
            lesson: lesson.id.clone(),
            step: step.id.clone(),
        };
        offered.insert(0, (texts.text("lesson.take_project"), take));
    }
    ui.add_space(kit.metrics().gap_xs);
    page::button_row(ui, |ui| {
        // Once the task is done, the main action is to go on.
        let mut main = !done && !view.not_made;
        for (label, act) in offered {
            let button = ActionButton::new(&label);
            let first = std::mem::take(&mut main);
            let button = if first { button.primary() } else { button };
            if ui.add(button).clicked() {
                acts.push(act);
            }
        }
        if done {
            return;
        }
        if view.offers_open
            && !view.project_open
            && support != Support::PlaceMissing
            && waits_for_project(lesson, condition, place)
            && open_button(ui, texts)
        {
            acts.push(Act::Shell(ShellRequest::Run(ActionId::OpenProject)));
        }
        let checkable = support == Support::Checkable;
        if checkable && quiet_button(ui, Icon::Refresh, &texts.text("lesson.check")).clicked() {
            acts.push(Act::CountRuns { again: true });
        }
        let label = if checkable {
            texts.text("lesson.by_hand_unchecked")
        } else {
            texts.text("lesson.by_hand")
        };
        let by_hand = ActionButton::new(&label).icon(Icon::Check);
        // Where nothing else can be done here, this is not to be overlooked.
        let by_hand = if main { by_hand } else { by_hand.quiet() };
        if ui.add(by_hand).clicked() {
            acts.push(Act::ByHand {
                lesson: lesson.id.clone(),
                step: step.id.clone(),
            });
        }
    });
}

/// That the step at `place` cannot be done in this build, in words: for a task (`task`) or
/// for a step to read.
pub fn place_missing(ctx: &AreaContext<'_>, place: Option<Place>, task: bool) -> String {
    let name = place
        .and_then(Place::text_key)
        .map(|key| ctx.texts.text(key))
        .unwrap_or_default();
    let key = if task {
        "lesson.place_missing_task"
    } else {
        "lesson.place_missing"
    };
    ctx.texts.format(key, &[("place", name.as_str())])
}

/// Why a checked condition does not hold yet, in words.
fn not_met(ctx: &AreaContext<'_>, condition: &Condition, facts: &WindowFacts) -> String {
    if condition.evaluate(facts) == ConditionStatus::Met {
        // It holds, but only through what was done before the step was opened.
        return ctx.texts.text("lesson.not_since");
    }
    match (condition, facts.finished_runs) {
        (Condition::RunsFinished { at_least }, Some(found)) => ctx.texts.format(
            "lesson.runs_needed",
            &[
                ("found", found.to_string().as_str()),
                ("needed", at_least.to_string().as_str()),
            ],
        ),
        _ => ctx.texts.text("lesson.not_met"),
    }
}

/// A question: the answers to choose from, and once the person has answered, what comes of it.
#[allow(clippy::too_many_arguments)]
pub fn question_ui(
    ui: &mut Ui,
    ctx: &AreaContext<'_>,
    lesson: &Lesson,
    step: &Step,
    question: &Question,
    done: bool,
    answers: &mut Answers,
    untrusted: bool,
    acts: &mut Vec<Act>,
) {
    let texts = ctx.texts;
    let answers = answers.of(&lesson.id, &step.id);
    let asked = Asked {
        question,
        texts,
        untrusted,
    };
    ui.add(Label::new(strong(texts.text("lesson.question"))).wrap());
    lesson_text(ui, question.text.get(texts.language()), untrusted);
    let given = if question.correct_answers == 1 {
        asked.one_ui(ui, answers)
    } else {
        asked.several_ui(ui, answers, done)
    };
    if let Some(chosen) = given {
        acts.push(Act::Answer {
            lesson: lesson.id.clone(),
            step: step.id.clone(),
            chosen,
        });
    }
    if done && answers.grade.is_none() {
        status_line(ui, Sign::Done, &texts.text("lesson.answered"));
    }
}

/// A question as it is drawn.
struct Asked<'a> {
    question: &'a Question,
    texts: &'a UiTexts,
    /// Whether its texts come from outside EasyLabs.
    untrusted: bool,
}

impl Asked<'_> {
    /// `text` without its marks, for the label of an answer.
    fn plain(&self, text: &Text) -> String {
        let text = text.get(self.texts.language());
        if self.untrusted {
            plain(&visible(text))
        } else {
            plain(text)
        }
    }

    /// Draws the answers with `add`, one group named by the question.
    fn answers_ui<R>(&self, ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
        ui.add_space(theme(ui).metrics().gap_s);
        let question = self.plain(&self.question.text);
        a11y::named_scope(ui, A11yRole::Group, &question, None, add).inner
    }

    /// Whether what was chosen is right; `failed` is the key of what is said if it is not.
    fn verdict_ui(&self, ui: &mut Ui, passed: bool, failed: &str) {
        let (text, sign) = if passed {
            (self.texts.text("lesson.passed"), Sign::Done)
        } else {
            (self.texts.text(failed), Sign::Attention)
        };
        a11y::named_scope(ui, A11yRole::Status, &text, None, |ui| {
            status_line(ui, sign, &text);
        });
    }

    /// Why `answer` is right or wrong.
    fn reason_ui(&self, ui: &mut Ui, answer: &Answer) {
        let reason = answer.reason.get(self.texts.language());
        lesson_text(ui, reason, self.untrusted);
    }

    /// The reason for `answer`, the one at `index`, under `head`: apart from the next one.
    fn headed_reason_ui(&self, ui: &mut Ui, index: usize, answer: &Answer, head: String) {
        ui.add_space(theme(ui).metrics().gap_s);
        ui.add(Label::new(strong(head)).wrap());
        ui.indent(("lesson.reason", index), |ui| self.reason_ui(ui, answer));
    }

    /// The answers to a question with one right one. To choose is to answer: what comes of it
    /// stands below the answer chosen, and which one is right is not given away. Returns the
    /// answer chosen in this frame.
    fn one_ui(&self, ui: &mut Ui, answers: &Answers) -> Option<Vec<usize>> {
        let gap = theme(ui).metrics().gap_s;
        let mut given = None;
        self.answers_ui(ui, |ui| {
            for (index, answer) in self.question.answers.iter().enumerate() {
                let mine = answers.chosen.contains(&index);
                let label = self.plain(&answer.text);
                // With an id that does not depend on what stands above it: a reason comes and
                // goes there, and the keyboard would be on another answer then.
                let id = ui.make_persistent_id(("lesson.answer", index));
                let place = UiBuilder::new().scope_id(id);
                let radio = ui.scope_builder(place, |ui| ui.radio(mine, label));
                // Also when it was chosen before: whoever chooses it again is told again.
                if radio.inner.clicked() {
                    given = Some(vec![index]);
                }
                if let Some(grade) = answers.grade.as_ref().filter(|_| mine) {
                    ui.indent(("lesson.reason", index), |ui| {
                        self.verdict_ui(ui, grade.passed, "lesson.failed_answer");
                        self.reason_ui(ui, answer);
                    });
                    ui.add_space(gap);
                }
            }
        });
        if answers.grade.as_ref().is_some_and(|grade| grade.passed) {
            let others = self.texts.text("lesson.why_others");
            page::fold(ui, "lesson.why_others", &others, false, |ui| {
                for (index, answer) in self.question.answers.iter().enumerate() {
                    if !answers.chosen.contains(&index) {
                        self.headed_reason_ui(ui, index, answer, self.plain(&answer.text));
                    }
                }
            });
        }
        given
    }

    /// The answers to a question with several right ones: they are chosen first and checked
    /// together, and after that every answer gets its reason. Returns the answers to check in
    /// this frame.
    fn several_ui(&self, ui: &mut Ui, answers: &mut Answers, done: bool) -> Option<Vec<usize>> {
        let texts = self.texts;
        let count = self.question.correct_answers.to_string();
        page::hint(
            ui,
            &texts.format("lesson.choose_several", &[("count", count.as_str())]),
        );
        self.answers_ui(ui, |ui| {
            for (index, answer) in self.question.answers.iter().enumerate() {
                let mut chosen = answers.chosen.contains(&index);
                if ui.checkbox(&mut chosen, self.plain(&answer.text)).changed() {
                    if chosen {
                        answers.chosen.insert(index);
                    } else {
                        answers.chosen.remove(&index);
                    }
                    answers.grade = None;
                }
            }
        });
        ui.add_space(theme(ui).metrics().gap_s);
        let check = ActionButton::new(&texts.text("lesson.check_answer"));
        // Once the question is answered, the main action is to go on.
        let check = if done { check } else { check.primary() };
        let checked = ui.add_enabled(!answers.chosen.is_empty(), check).clicked();
        if let Some(grade) = &answers.grade {
            self.verdict_ui(ui, grade.passed, "lesson.failed_several");
            for (index, answer) in self.question.answers.iter().enumerate() {
                let verdict = if answer.correct {
                    texts.text("lesson.right")
                } else {
                    texts.text("lesson.wrong")
                };
                let mine = if answers.chosen.contains(&index) {
                    format!(" ({})", texts.text("lesson.chosen"))
                } else {
                    String::new()
                };
                let head = format!("{verdict}{mine}: {}", self.plain(&answer.text));
                self.headed_reason_ui(ui, index, answer, head);
            }
        }
        checked.then(|| answers.chosen.iter().copied().collect())
    }
}
