//! Removing the dataset of text that is chosen: the button at the end of its details, the
//! question before anything goes, and what became of it.
//!
//! The question says what is deleted and what stays, and names what uses the dataset: recipes
//! that need another one afterwards and runs that cannot go on. That is looked up first, in the
//! background. While a run computes with the dataset there is no question, only the reason why
//! it stays. The answer that keeps the dataset comes first and has the keyboard focus.
//!
//! One whose description is damaged goes the same way, but nobody can check whether its files were
//! changed: the question about it says so.
//!
//! A removal that began is not stopped, and the window waits for its end before it closes. One
//! that ended halfway leaves a rest that holds the name; it stands in the list with the way to
//! remove it (`leftovers`), and the reason above it.

use super::in_front;
use super::media::card;
use super::parts::{DataPart, End, look};
use super::safe_text::visible_line;
use super::view::whole;
use super::{DataArea, Listing, project_of};
use crate::areas::part::AreaPart;
use crate::{AreaContext, ShellRequest, UiTexts};
use easylabs_egui_kit::{
    CardContent, Sign, a11y, message_card, page, primary_button, progress_row, status_line, theme,
};
use easylabs_workbench::{
    CoreFailure, DatasetInfo, DatasetUse, Msg, SplitIntegrity, TaskHandle, TaskId,
};
use egui::Ui;
use egui::accesskit::Role as A11yRole;
use std::sync::Arc;

/// The code of a removal refused because a file is not the one that was added.
const NOT_OWN_FILE: &str = "EL-DATA-025";

/// The most recipes, runs or files the question names one by one.
const MOST_NAMED: usize = 5;

/// How a removal ended that was not refused.
enum Removed {
    /// Everything is gone.
    Whole,
    /// It ended after the description was gone, for this reason, and a rest is left.
    Halfway(CoreFailure),
}

/// How far the removal of a dataset is; each step with the name of the dataset.
#[derive(Default)]
enum Step {
    #[default]
    Idle,
    /// What uses it is being looked up.
    Looking(String, TaskHandle<DatasetUse>),
    /// The person is asked, or told why it cannot go now.
    Asking(String, DatasetUse),
    Removing(String, TaskHandle<Removed>),
    /// It was refused: nothing is gone.
    Refused(String, CoreFailure),
    /// It ended halfway.
    Halfway(String, CoreFailure),
}

/// What takes the keyboard focus once it is drawn.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Focus {
    /// The button that begins.
    Start,
    /// The answer that changes nothing.
    Keep,
}

/// What the person did in the part this frame.
enum Act {
    Ask,
    CancelLooking,
    /// Keep the dataset, or close what was said about it.
    Keep,
    Remove,
}

/// Removing a dataset of text.
#[derive(Default)]
pub(super) struct RemovePart {
    step: Step,
    focus: Option<Focus>,
}

impl RemovePart {
    /// Looks up what uses the dataset `name`, to ask about it afterwards.
    fn look_up(&mut self, name: &str, area: &DataArea, ctx: &AreaContext<'_>) {
        let Some(project) = project_of(ctx) else {
            return;
        };
        let source = Arc::clone(&area.source);
        let about = name.to_owned();
        let label = Msg::new("data.remove.task_look");
        let task = ctx.tasks.spawn(label, true, move |task| {
            source.dataset_use(&project, &about, task)
        });
        self.step = Step::Looking(name.to_owned(), task);
    }

    /// Removes the dataset `name`. Once it began, a removal is not stopped.
    fn remove(&mut self, name: &str, area: &DataArea, ctx: &AreaContext<'_>) {
        let Some(project) = project_of(ctx) else {
            return;
        };
        let source = Arc::clone(&area.source);
        let about = name.to_owned();
        let label = Msg::new("media.window.task_remove");
        let task = ctx.tasks.spawn(label, false, move |task| {
            let Err(failure) = source.remove_dataset(&project, &about, task) else {
                return Ok(Removed::Whole);
            };
            // One that ended halfway left a rest under the name.
            let left = source
                .unusable_datasets(&project, task)
                .is_ok_and(|found| found.unfinished.contains(&about));
            if left {
                Ok(Removed::Halfway(failure))
            } else {
                Err(failure)
            }
        });
        self.step = Step::Removing(name.to_owned(), task);
    }

    /// Removes the dataset `name` without a question: it was just added, and adding it is taken
    /// back. The file it came from stays.
    pub(super) fn take_back(&mut self, name: &str, area: &DataArea, ctx: &AreaContext<'_>) {
        if !self.is_removing() {
            self.cancel();
            self.remove(name, area, ctx);
        }
    }

    /// Whether a removal runs.
    pub(super) fn is_removing(&self) -> bool {
        matches!(self.step, Step::Removing(..))
    }

    fn apply(&mut self, act: Act, name: &str, area: &DataArea, ctx: &AreaContext<'_>) {
        match act {
            Act::Ask => self.look_up(name, area, ctx),
            Act::CancelLooking => {
                self.cancel();
            }
            Act::Keep => {
                self.step = Step::Idle;
                self.focus = Some(Focus::Start);
            }
            Act::Remove => self.remove(name, area, ctx),
        }
    }

    /// Cancels looking up what uses the dataset. Nothing else can be cancelled.
    fn cancel(&self) -> bool {
        matches!(&self.step, Step::Looking(_, task) if task.cancel())
    }

    /// The next step once `task`, which removes the dataset `name`, ended.
    fn after_removing(
        &mut self,
        name: String,
        task: TaskHandle<Removed>,
        area: &mut DataArea,
        ctx: &mut AreaContext<'_>,
    ) -> Step {
        let (said, next) = match look(&task) {
            End::Running(_) => return Step::Removing(name, task),
            End::Done(Removed::Whole) => {
                let shown = area.shown_name(&name, ctx);
                let said = ctx
                    .texts
                    .format("media.window.removed", &[("name", &shown)]);
                (said, None)
            }
            // What is left stands in the list under the name of its files.
            End::Done(Removed::Halfway(failure)) => {
                let shown = visible_line(&name);
                let said = ctx.texts.format("data.remove.halfway", &[("name", &shown)]);
                (said, Some(Step::Halfway(name.clone(), failure)))
            }
            End::Failed(failure) => {
                self.focus = Some(Focus::Start);
                let said = ctx.texts.text("media.window.remove_failed");
                ctx.request(ShellRequest::Announce(said));
                area.read(ctx);
                return Step::Refused(name, failure);
            }
            End::Cancelled => {
                area.read(ctx);
                return Step::Idle;
            }
        };
        ctx.request(ShellRequest::Announce(said));
        // A dataset that gets the name later is another one.
        area.held_out.remove(&name);
        if area.just_added.as_ref() == Some(&name) {
            area.just_added = None;
        }
        // Whoever went on to another dataset meanwhile stays there.
        if area.selected.as_ref() == Some(&name) || area.damaged.as_ref() == Some(&name) {
            area.leave_dataset();
            area.focus_add = true;
            in_front::list(ctx);
        }
        area.read(ctx);
        next.unwrap_or_default()
    }

    /// Draws the part at the end of the details of the dataset `name`, whose description is
    /// damaged.
    pub(super) fn damaged_ui(
        &mut self,
        ui: &mut Ui,
        name: &str,
        area: &DataArea,
        ctx: &AreaContext<'_>,
    ) {
        let shown = visible_line(name);
        let question = |_: &DatasetUse| {
            ctx.texts
                .format("data.remove.question_damaged", &[("name", &shown)])
        };
        self.place_ui(ui, name, &shown, &question, area, ctx);
    }

    /// Draws the part for the dataset `name`, which the window calls `shown`, and does what was
    /// chosen; `question` is what is asked before it goes.
    fn place_ui(
        &mut self,
        ui: &mut Ui,
        name: &str,
        shown: &str,
        question: &dyn Fn(&DatasetUse) -> String,
        area: &DataArea,
        ctx: &AreaContext<'_>,
    ) {
        ui.add_space(theme(ui).metrics().gap_m);
        let act = ui.push_id("text_remove", |ui| {
            self.dataset_ui(ui, name, shown, question, ctx.texts)
        });
        if let Some(act) = act.inner {
            self.apply(act, name, area, ctx);
        }
    }

    /// Draws the step the part is in for the dataset `name`; see [`Self::place_ui`].
    fn dataset_ui(
        &mut self,
        ui: &mut Ui,
        name: &str,
        shown: &str,
        question: &dyn Fn(&DatasetUse) -> String,
        texts: &UiTexts,
    ) -> Option<Act> {
        let focus = self.focus.take();
        let start = focus == Some(Focus::Start);
        match &self.step {
            Step::Looking(about, _) if about == name => {
                let label = texts.text("data.remove.looking");
                a11y::named_scope(ui, A11yRole::Group, &label, None, |ui| {
                    progress_row(ui, &label, None, true)
                })
                .inner
                .then_some(Act::CancelLooking)
            }
            Step::Asking(about, used) if about == name => {
                let keep = focus == Some(Focus::Keep);
                if used.running.is_empty() {
                    question_ui(ui, &question(used), used, keep, texts)
                } else {
                    in_use_ui(ui, used, keep, texts)
                }
            }
            Step::Removing(about, _) if about == name => {
                let label = texts.format("data.remove.running", &[("name", shown)]);
                a11y::named_scope(ui, A11yRole::Group, &label, None, |ui| {
                    progress_row(ui, &label, None, false)
                });
                None
            }
            Step::Refused(about, failure) if about == name => {
                let closed = message_card(ui, &refused_card(shown, failure, texts));
                ui.add_space(theme(ui).metrics().gap_s);
                let again = start_ui(ui, true, start, texts);
                closed.map(|_| Act::Keep).or(again)
            }
            Step::Removing(..) => start_ui(ui, false, false, texts),
            _ => start_ui(ui, true, start, texts),
        }
    }
}

/// The button that begins, and what it does; off while another dataset goes.
fn start_ui(ui: &mut Ui, idle: bool, focus: bool, texts: &UiTexts) -> Option<Act> {
    let label = texts.text("data.remove.start");
    let hint = texts.text(if idle {
        "data.remove.hint"
    } else {
        "data.remove.busy"
    });
    let button = ui
        .add_enabled_ui(idle, |ui| ui.button(label.as_str()))
        .inner;
    a11y::name(ui.ctx(), button.id, &label, Some(&hint));
    if focus {
        button.request_focus();
    }
    page::hint(ui, &hint);
    button.clicked().then_some(Act::Ask)
}

/// Why the dataset cannot go now: the runs of `used` compute with it.
fn in_use_ui(ui: &mut Ui, used: &DatasetUse, focus: bool, texts: &UiTexts) -> Option<Act> {
    let names = names_line(&texts.run_names(&used.running), texts);
    let said = texts.format("data.remove.in_use", &[("names", &names)]);
    a11y::named_scope(ui, A11yRole::Group, &said, None, |ui| {
        status_line(ui, Sign::Attention, &said);
        let close = ui.button(texts.text("media.window.close"));
        if focus {
            close.request_focus();
        }
        close.clicked().then_some(Act::Keep)
    })
    .inner
}

/// What is asked before `dataset`, which the window calls `shown`, goes.
fn question(dataset: &DatasetInfo, shown: &str, used: &DatasetUse, texts: &UiTexts) -> String {
    match copies(dataset, used) {
        0 => texts.format("data.remove.question_no_files", &[("name", shown)]),
        count => {
            let count = whole(count, texts);
            let known = [("name", shown), ("count", count.as_str())];
            texts.format("data.remove.question", &known)
        }
    }
}

/// The question `question` before a dataset is removed, with what `used` says besides. The
/// answer that keeps the dataset comes first.
fn question_ui(
    ui: &mut Ui,
    question: &str,
    used: &DatasetUse,
    focus: bool,
    texts: &UiTexts,
) -> Option<Act> {
    let lines = consequences(used, texts);
    let more: Vec<&str> = lines.iter().map(|(_, line)| line.as_str()).collect();
    a11y::named_scope(ui, A11yRole::Group, question, Some(&more.join(" ")), |ui| {
        status_line(ui, Sign::Attention, question);
        for (sign, line) in &lines {
            status_line(ui, *sign, line);
        }
        let mut act = None;
        page::button_row(ui, |ui| {
            let keep = primary_button(ui, &texts.text("media.window.keep"));
            if focus {
                keep.request_focus();
            }
            if keep.clicked() {
                act = Some(Act::Keep);
            }
            if ui.button(texts.text("data.remove.now")).clicked() {
                act = Some(Act::Remove);
            }
        });
        act
    })
    .inner
}

/// How many files are deleted with `dataset`: those of its parts that are there and not kept.
fn copies(dataset: &DatasetInfo, used: &DatasetUse) -> u64 {
    let is_missing = |part: &str| {
        dataset
            .splits
            .iter()
            .any(|(name, state)| name == part && matches!(state, SplitIntegrity::Missing))
    };
    let splits = dataset.manifest.splits.iter();
    let deleted =
        splits.filter(|split| !used.kept.contains(&split.file) && !is_missing(&split.name));
    deleted.count() as u64
}

/// What the person has to know besides: what cannot go on without the dataset, and what stays.
fn consequences(used: &DatasetUse, texts: &UiTexts) -> Vec<(Sign, String)> {
    // A run is called here as everywhere else, by its day and time.
    let unfinished = texts.run_names(&used.unfinished);
    let finished = texts.run_names(&used.finished);
    let mut lines: Vec<(Sign, String)> = [
        (Sign::Attention, "data.remove.recipes", &used.recipes),
        (Sign::Attention, "data.remove.unfinished", &unfinished),
        (Sign::Hint, "data.remove.finished", &finished),
        (Sign::Hint, "data.remove.kept", &used.kept),
    ]
    .into_iter()
    .filter(|(_, _, names)| !names.is_empty())
    .map(|(sign, key, names)| {
        let names = names_line(names, texts);
        (sign, texts.format(key, &[("names", &names)]))
    })
    .collect();
    if used.recipes.is_empty() && used.unfinished.is_empty() && used.finished.is_empty() {
        lines.push((Sign::Hint, texts.text("data.remove.unused")));
    }
    lines
}

/// `names` as one line; of a long list the first ones and how many more there are.
pub(crate) fn names_line(names: &[String], texts: &UiTexts) -> String {
    let first: Vec<String> = names
        .iter()
        .take(MOST_NAMED)
        .map(|name| visible_line(name))
        .collect();
    let line = first.join(", ");
    match names.len().saturating_sub(MOST_NAMED) {
        0 => line,
        more => {
            let more = whole(more as u64, texts);
            texts.format("data.remove.more", &[("names", &line), ("count", &more)])
        }
    }
}

/// Why the dataset the window calls `name` was not removed, with what to do.
fn refused_card(name: &str, failure: &CoreFailure, texts: &UiTexts) -> CardContent {
    let title = texts.text("media.window.remove_failed");
    let close = vec![texts.text("media.window.close")];
    let content = card(failure, title, &[("dataset", name)], texts, close);
    if failure.code != NOT_OWN_FILE {
        return content;
    }
    // Its explanation names the file, which only the technical details hold here.
    CardContent {
        what: texts.text("data.remove.changed_what"),
        fix: texts.text("data.remove.changed_fix"),
        ..content
    }
}

impl AreaPart<DataArea> for RemovePart {
    fn forget(&mut self) {
        // What is being removed goes on to its end: half a removal helps nobody.
        self.cancel();
        *self = Self::default();
    }

    fn update(&mut self, area: &mut DataArea, ctx: &mut AreaContext<'_>) {
        self.step = match std::mem::take(&mut self.step) {
            Step::Looking(name, task) => match look(&task) {
                End::Running(_) => Step::Looking(name, task),
                End::Done(used) => {
                    self.focus = Some(Focus::Keep);
                    Step::Asking(name, used)
                }
                End::Failed(failure) => {
                    self.focus = Some(Focus::Start);
                    let said = ctx.texts.text("media.window.remove_failed");
                    ctx.request(ShellRequest::Announce(said));
                    Step::Refused(name, failure)
                }
                End::Cancelled => {
                    self.focus = Some(Focus::Start);
                    Step::Idle
                }
            },
            Step::Removing(name, task) => self.after_removing(name, task, area, ctx),
            // The reason goes with the rest it is about.
            Step::Halfway(name, _)
                if matches!(area.listing, Listing::Ready(_))
                    && !area.unusable.unfinished.contains(&name) =>
            {
                Step::Idle
            }
            other => other,
        };
    }

    fn cancel_task(&mut self, id: TaskId) -> bool {
        let own = matches!(&self.step, Step::Looking(_, task) if task.id() == id);
        own && self.cancel()
    }

    fn is_busy(&self) -> bool {
        matches!(self.step, Step::Looking(..) | Step::Removing(..))
    }

    /// Files are removed from the project: the window waits for the end.
    fn is_saving(&self) -> bool {
        matches!(self.step, Step::Removing(..))
    }
}

impl DataPart for RemovePart {
    /// Why a removal ended halfway, above the rest it left. Its dataset is not listed any more.
    fn list_ui(&mut self, ui: &mut Ui, area: &mut DataArea, ctx: &mut AreaContext<'_>) {
        let Step::Halfway(name, failure) = &self.step else {
            return;
        };
        let texts = ctx.texts;
        let shown = visible_line(name);
        let title = texts.format("data.remove.halfway", &[("name", &shown)]);
        let close = vec![texts.text("media.window.close")];
        let content = card(failure, title, &[("dataset", &shown)], texts, close);
        let closed = ui.push_id("text_removed_halfway", |ui| message_card(ui, &content));
        ui.add_space(theme(ui).metrics().gap_s);
        if closed.inner.is_some() {
            self.step = Step::Idle;
            area.focus_add = true;
        }
    }

    fn end_ui(
        &mut self,
        ui: &mut Ui,
        dataset: &DatasetInfo,
        area: &mut DataArea,
        ctx: &mut AreaContext<'_>,
    ) {
        let name = dataset.manifest.name.as_str();
        let shown = area.shown_name(name, ctx);
        let question = |used: &DatasetUse| question(dataset, &shown, used, ctx.texts);
        self.place_ui(ui, name, &shown, &question, area, ctx);
    }

    /// A question is only about the dataset it was asked for. One that is being removed goes on,
    /// and why one was not removed stays with it: the person may look at another one by then.
    fn dataset_chosen(&mut self) {
        self.cancel();
        if matches!(self.step, Step::Looking(..) | Step::Asking(..)) {
            self.step = Step::Idle;
        }
        self.focus = None;
    }
}
