//! The first answer of a model that has just been trained: once, and without being asked. It goes
//! on from an example out of data it was not trained on, and stands below the curve of its run.
//!
//! Only a run that finished here gets one, and only while nothing else trains: the next run has
//! the computer for itself. Nobody asked for it, so it goes if somebody comes to "Try it" before
//! it is there, and nothing that goes wrong with it is reported: "Try it" says that to whoever
//! asks there.

use super::dataset::Reading;
use super::parts::TrainPart;
use super::state::{Closing, JobOutcome, TrainState, in_free_profile, project_of};
use super::text::visible_line;
use crate::areas::part::AreaPart;
use crate::windows::try_out::answer::{Answer, Happened};
use crate::windows::try_out::written::{Line, lines};
use crate::{AreaContext, ShellRequest, UiTexts};
use easylabs_egui_kit::page;
use easylabs_workbench::{
    Area, Msg, RunId, TaskId, TryOutChance, TryOutModel, TryOutRequest, TryOutSettings,
};
use egui::{Label, TextStyle, Ui};
use std::sync::Arc;

/// How many lines the place of the answer has from the start: its title and three of the text,
/// as many as an answer of short sentences takes.
pub(super) const LINES_KEPT: f32 = 4.0;
/// How many lines of the text are shown.
const LINES_SHOWN: usize = 4;
/// How many characters of the input and the answer are shown together.
const SHOWN: usize = 160;
/// How many of them the input keeps when there is not room for both.
const INPUT_KEEPS: usize = 80;

/// The first answer of the model trained last.
#[derive(Default)]
pub(super) struct FirstAnswerPart {
    /// The run whose model answers; none while there is nothing to show.
    run: Option<RunId>,
    /// What its model takes as an input, while that is read.
    model: Reading<TryOutModel>,
    answer: Option<Answer>,
    /// Whether "Try it" was open when it was last looked at.
    try_out_open: bool,
    /// The window, to be drawn again when a piece of the answer arrives.
    window: Option<egui::Context>,
}

impl FirstAnswerPart {
    /// Draws the answer of the model of `run`, if it is the one that answers. Its place is as high
    /// from the start as a usual answer, so that what comes below it stays where it is.
    pub(super) fn ui(&self, ui: &mut Ui, run: &RunId, texts: &UiTexts) {
        if self.run.as_ref() != Some(run) {
            return;
        }
        let line = ui.text_style_height(&TextStyle::Body);
        let height = LINES_KEPT * line + (LINES_KEPT - 1.0) * ui.spacing().item_spacing.y;
        ui.scope(|ui| {
            ui.set_min_height(height);
            let Some(answer) = self.answer.as_ref().filter(|answer| !answer.is_empty()) else {
                page::hint(ui, &texts.text("train.first_answer.waiting"));
                return;
            };
            if let Some((_, best)) = &answer.classes {
                if let Some(likeliest) = best.first() {
                    ui.add(Label::new(class_line(answer, likeliest, texts)).wrap());
                }
                return;
            }
            page::subheading(ui, &texts.text("train.first_answer.title"));
            for line in excerpt(&answer.question.prompt, &answer.text, !answer.runs_on) {
                line.ui(ui);
            }
        });
    }

    /// Asks `model` for what comes after the first of its examples it can take, as it is at the
    /// end of its run. Without such an example nobody is asked.
    fn ask(&mut self, model: &TryOutModel, ctx: &AreaContext<'_>) {
        let fits = |input: &str| (1..=model.context).contains(&model.input.tokens(input));
        let example = model.examples.iter().find(|known| fits(&known.input));
        let (Some(checkpoint), Some(example)) = (model.checkpoints.last(), example) else {
            return;
        };
        let question = TryOutRequest {
            run: model.run.clone(),
            checkpoint: Some(checkpoint.name.clone()),
            prompt: example.input.clone(),
            settings: TryOutSettings::default(),
        };
        self.answer = Some(Answer::ask(question, model, ctx));
    }

    /// Whether the model is still read or still answers.
    fn is_under_way(&self) -> bool {
        self.model.is_running() || self.answer.as_ref().is_some_and(Answer::is_under_way)
    }

    /// Somebody comes to "Try it" to ask the model themselves. Two answers at a time keep each
    /// other waiting, so the one nobody asked for goes, unless it is there already.
    pub(super) fn give_way(&mut self) {
        if self.is_under_way() {
            self.let_go();
        }
    }

    /// Whether "Try it" was opened since it was last looked at.
    fn sees_try_out_open(&mut self, ctx: &AreaContext<'_>) -> bool {
        let open = ctx.state.try_out_open;
        let was_open = std::mem::replace(&mut self.try_out_open, open);
        open && !was_open
    }

    /// Shows nothing any more, and stops what is under way.
    fn let_go(&mut self) {
        self.model.cancel();
        self.model = Reading::default();
        if let Some(mut answer) = self.answer.take() {
            answer.abandon();
        }
        self.run = None;
    }
}

impl AreaPart<TrainState> for FirstAnswerPart {
    fn forget(&mut self) {
        self.let_go();
    }

    fn update(&mut self, state: &mut TrainState, ctx: &mut AreaContext<'_>) {
        if self.sees_try_out_open(ctx) {
            self.give_way();
        }
        let Some(run) = self.run.clone() else {
            return;
        };
        if state.job.is_some() || state.starting.is_some() {
            self.let_go();
            return;
        }
        self.model.poll();
        if let Some(model) = self.model.value.take() {
            self.ask(&model, ctx);
        }
        let Some(answer) = &mut self.answer else {
            // Nothing can be asked, unless the model is still being read.
            if !self.model.is_running() {
                self.let_go();
            }
            return;
        };
        let Some(window) = &self.window else {
            return;
        };
        let Some(happened) = answer.poll(window) else {
            return;
        };
        if happened != Happened::Finished || answer.is_empty() {
            self.let_go();
            return;
        }
        // To somebody who looks at something else, "below the curve" says nothing.
        if ctx.state.area == Area::Train && state.run_on_screen() == Some(&run) {
            let said = ctx.texts.text("train.first_answer.said");
            ctx.request(ShellRequest::Announce(said));
        }
    }

    fn overlay_ui(
        &mut self,
        window: &egui::Context,
        _state: &mut TrainState,
        _ctx: &mut AreaContext<'_>,
    ) {
        if self.window.is_none() {
            self.window = Some(window.clone());
        }
    }

    fn runs_removed(
        &mut self,
        gone: &[RunId],
        _state: &mut TrainState,
        _ctx: &mut AreaContext<'_>,
    ) {
        if self.run.as_ref().is_some_and(|run| gone.contains(run)) {
            self.let_go();
        }
    }

    fn cancel_task(&mut self, task: TaskId) -> bool {
        let starts = |answer: &Answer| answer.is_started_by(task);
        let is_mine = self.model.cancel_if(task) || self.answer.as_ref().is_some_and(starts);
        if is_mine {
            self.let_go();
        }
        is_mine
    }

    /// Only while the model is read. Nothing waits for the answer itself.
    fn is_busy(&self) -> bool {
        self.model.is_running()
    }
}

impl TrainPart for FirstAnswerPart {
    fn job_ended(
        &mut self,
        run: &RunId,
        outcome: &JobOutcome,
        state: &mut TrainState,
        ctx: &mut AreaContext<'_>,
    ) {
        // In the free profile nothing runs that the person did not ask for.
        let may_ask = *outcome == JobOutcome::Finished
            && state.closing == Closing::Open
            && !in_free_profile(ctx);
        let Some(project) = project_of(ctx).filter(|_| may_ask) else {
            return;
        };
        self.let_go();
        self.run = Some(run.clone());
        let run = run.clone();
        let core = Arc::clone(&ctx.services.core);
        self.model.start(
            ctx.tasks
                .spawn(Msg::new("task.try_out_model"), true, move |task| {
                    core.try_out_model(&project, &run, task)
                }),
        );
    }
}

/// What a model that tells classes apart says to the input of `answer`, and what is right as far
/// as the data says it.
fn class_line(answer: &Answer, likeliest: &TryOutChance, texts: &UiTexts) -> String {
    let language = texts.language();
    let input = beginning(&answer.question.prompt);
    let class = visible_line(likeliest.name.get(language));
    match &answer.right {
        Some(right) => texts.format(
            "train.first_answer.classes_right",
            &[
                ("input", &input),
                ("class", &class),
                ("right", &visible_line(right.get(language))),
            ],
        ),
        None => texts.format(
            "train.first_answer.classes",
            &[("input", &input), ("class", &class)],
        ),
    }
}

/// `text` on one line, and only its beginning if it is long.
fn beginning(text: &str) -> String {
    let mut shown: String = text.chars().take(SHOWN).collect();
    if shown.len() < text.len() {
        goes_on(&mut shown);
    }
    visible_line(&shown.replace(['\r', '\n'], " "))
}

/// The end of `input` and the beginning of the `answer` that goes on from it, as much as the
/// place below the curve shows. A long input gives way to the answer. With `apart` a space
/// stands between the two.
fn excerpt(input: &str, answer: &str, apart: bool) -> Vec<Line> {
    // The answer goes on from the last line of the input, or stands below it.
    let given = input.trim_end_matches(['\r', '\n']);
    let line = given.rsplit('\n').next().unwrap_or(given);
    let room = SHOWN - answer.chars().count().min(SHOWN - INPUT_KEEPS);
    let skipped = line.chars().count().saturating_sub(room);
    let mut before: String = line.chars().skip(skipped).collect();
    let room = SHOWN - before.chars().count();
    if skipped > 0 || line.len() < given.len() {
        before.insert(0, '…');
    }
    if given.len() < input.len() {
        before.push('\n');
    }
    let mut after: String = answer.chars().take(room).collect();
    let is_cut = after.len() < answer.len();
    if apart && !after.starts_with(char::is_whitespace) {
        after.insert(0, ' ');
    }
    let mut shown = lines(&before, &after);
    while shown.len() > 1 && shown.last().is_some_and(Line::is_empty) {
        shown.pop();
    }
    // An answer ends where its length is reached: where it is made of lines, mostly inside one.
    // Such a line is left out; the dots behind the one before say that the answer goes on.
    let is_begun = after.contains('\n') && !after.ends_with('\n');
    let has_more = is_cut || is_begun || shown.len() > LINES_SHOWN;
    if is_begun && shown.len() > 1 {
        shown.pop();
    }
    shown.truncate(LINES_SHOWN);
    if has_more && let Some(last) = shown.last_mut() {
        goes_on(&mut last.answer);
    }
    shown
}

/// Marks at the end of `text` that it goes on: right after a letter, whose word may be cut, and
/// after everything else with a space.
fn goes_on(text: &mut String) {
    let end = text.trim_end().len();
    text.truncate(end);
    if !text.is_empty() && !text.ends_with(char::is_alphanumeric) {
        text.push(' ');
    }
    text.push('…');
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The lines of [`excerpt`], the input and the answer of each parted by a bar.
    fn shown(input: &str, answer: &str) -> Vec<String> {
        excerpt(input, answer, false)
            .into_iter()
            .map(|line| format!("{}|{}", line.input, line.answer))
            .collect()
    }

    #[test]
    fn an_answer_of_one_line_stands_there_as_it_is() {
        assert_eq!(shown("abc", "defa"), ["abc|defa"]);
        assert_eq!(shown("The ", "cat sleeps."), ["The |cat sleeps."]);
    }

    #[test]
    fn tokens_with_names_are_parted_from_the_input() {
        let parted = |input: &str, answer: &str| excerpt(input, answer, true);
        assert_eq!(parted("0 1", "2 3")[0].answer, " 2 3");
        assert_eq!(
            parted("0 1", " 2 3")[0].answer,
            " 2 3",
            "one space is enough"
        );
    }

    #[test]
    fn a_line_break_of_the_answer_stays_one_and_a_begun_line_is_left_out() {
        let answer = " laughs at the window.\nThe old man likes the dog.\nThe mouse sees a";
        assert_eq!(
            shown("The cat", answer),
            [
                "The cat| laughs at the window.",
                "|The old man likes the dog. …",
            ]
        );
        assert_eq!(shown("The cat", " laughs at\nthe"), ["The cat| laughs at…"]);
        assert_eq!(
            shown("The cat", " laughs.\r\nThe dog sleeps.\r\n"),
            ["The cat| laughs.", "|The dog sleeps."],
            "the last line is whole"
        );
    }

    #[test]
    fn at_most_four_lines_are_shown() {
        assert_eq!(
            shown("One", " is.\nTwo are.\nThree are.\nFour are.\nFive are.\n"),
            ["One| is.", "|Two are.", "|Three are.", "|Four are. …"]
        );
    }

    #[test]
    fn of_an_input_of_many_lines_the_last_one_is_shown() {
        assert_eq!(shown("One.\nTwo", " are."), ["…Two| are."]);
        assert_eq!(shown("One.\nTwo.\n", "Three."), ["…Two.|", "|Three."]);
        assert_eq!(shown("One.\n\n\n\n", "Two."), ["One.|", "|Two."]);
    }

    #[test]
    fn a_long_input_gives_way_to_the_answer() {
        let input = format!("{}end", "a".repeat(300));
        let lines = excerpt(&input, &"b".repeat(300), false);
        assert_eq!(lines.len(), 1);
        assert_eq!(lines[0].input.chars().count(), INPUT_KEEPS + 1);
        assert!(lines[0].input.starts_with('…') && lines[0].input.ends_with("end"));
        assert_eq!(lines[0].answer.chars().count(), SHOWN - INPUT_KEEPS + 1);
        assert!(lines[0].answer.ends_with('…'));

        // Beside a short answer more of the input has room; the dots come in addition.
        let lines = excerpt(&input, "bc", false);
        assert_eq!(lines[0].input.chars().count(), SHOWN - 1);
        assert_eq!(lines[0].answer, "bc");

        let lines = excerpt("a", &"b".repeat(300), false);
        assert_eq!(lines[0].input, "a");
        assert_eq!(lines[0].answer.chars().count(), SHOWN);
    }

    #[test]
    fn a_long_input_with_a_class_is_cut_at_its_end() {
        assert_eq!(beginning("a\nb"), "a b");
        let short = beginning(&"word. ".repeat(100));
        assert!(short.ends_with("word. word…"), "{short}");
        assert_eq!(short.chars().count(), SHOWN + 1);
    }
}
