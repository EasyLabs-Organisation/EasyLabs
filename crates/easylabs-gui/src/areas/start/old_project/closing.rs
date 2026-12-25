//! The question before the window closes while a project is taken over. Copying a large one takes
//! a while, and closing breaks it off: the person decides, because the time spent is lost.

use super::words::Words;
use super::{OldProjects, going_on};
use crate::dialogs::{BreakOff, break_off_ui, run_question_id, take_forward};
use crate::{AreaContext, ShellRequest};
use easylabs_workbench::TaskId;
use egui::{Context, Id};

/// Where the question stands.
#[derive(Debug, Default)]
pub(super) struct Closing {
    /// Whether the question was asked and has no answer yet.
    asking: bool,
    /// Whether its safe answer takes the keyboard focus in the next frame.
    focus: bool,
    /// The take-over the person agreed to break off. The window does not ask about it again
    /// while it ends.
    agreed: Option<TaskId>,
}

impl OldProjects {
    /// Whether closing the window now would break off a take-over that the person has not
    /// agreed to break off.
    pub(crate) fn holds_close(&self) -> bool {
        let agreed = self.closing.agreed;
        self.taking
            .as_ref()
            .is_some_and(|task| agreed != Some(task.id()))
    }

    /// Puts the question on screen.
    pub(crate) fn ask_before_closing(&mut self) {
        self.closing.asking = true;
        self.closing.focus = true;
    }

    /// Whether the question is on screen. It is not once the take-over has ended, so that the
    /// new project is opened then and its report is seen.
    pub(crate) fn asks_before_closing(&self) -> bool {
        self.closing.asking && self.holds_close()
    }

    /// Draws the question, if it is open, and does what the person answers.
    pub(crate) fn closing_ui(&mut self, window: &Context, ctx: &mut AreaContext<'_>) {
        if !self.asks_before_closing() {
            self.closing.asking = false;
            return;
        }
        let (Some(task), Ok(words)) = (&self.taking, Words::new(ctx.texts)) else {
            return;
        };
        let question = BreakOff {
            id: Id::unique("old_project.close"),
            title: words.t("close.title"),
            lines: vec![going_on(
                &words.t("work.label"),
                self.progress.as_ref(),
                &words,
            )],
            note: words.t("close.note"),
            keep: words.t("close.keep"),
            stop: words.t("close.stop"),
        };
        let forward = take_forward(window, run_question_id());
        let focus = std::mem::take(&mut self.closing.focus) || forward;
        let Some(stop) = break_off_ui(window, &question, focus) else {
            return;
        };
        self.closing.asking = false;
        if stop {
            self.closing.agreed = Some(task.id());
            task.cancel();
            ctx.request(ShellRequest::CloseWindow);
        }
    }
}
