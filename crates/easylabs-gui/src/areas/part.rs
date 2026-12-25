//! Parts of an area that live in a file of their own.
//!
//! An area is one view with one state. A part adds something to it (exporting a run,
//! groups of seeds, media datasets) without a line in the files of the area: the area holds
//! its parts in one place and hands each of them everything the window asks of the area, in
//! a fixed order. A part draws at the places its area gives it.
//!
//! While a part works, it holds the state of the area (`area`) and may use everything on
//! it; the parts themselves are out of the area then, so a call that would ask the parts
//! again finds none of them.

use crate::AreaContext;
use crate::dialogs::FreeProfileReply;
use crate::saving::RunQuestion;
use easylabs_workbench::{ActionFacts, ActionId, RunId, TaskId};

/// What the window asks of a part of the area `S`. Whatever a part does not implement, it
/// does not do.
pub(crate) trait AreaPart<S> {
    /// Forgets everything of the project before and cancels the tasks of the part: another
    /// project opened, or none.
    fn forget(&mut self);

    /// Called once per frame, whether the area is shown or not: the place to poll
    /// background tasks. Must return at once.
    fn update(&mut self, _area: &mut S, _ctx: &mut AreaContext<'_>) {}

    /// Draws what the part shows over the window, such as a question of its own.
    fn overlay_ui(&mut self, _window: &egui::Context, _area: &mut S, _ctx: &mut AreaContext<'_>) {}

    /// The question the part shows itself (in [`overlay_ui`](Self::overlay_ui)), if one is open.
    /// The area passes it on as its own ([`AreaView::question`](crate::AreaView::question)), so
    /// that no other question, project or close of the window passes it.
    fn question(&self) -> Option<RunQuestion> {
        None
    }

    /// Does `action` if it belongs to this part; `false` if not. An action that is refused
    /// with a reason counts as done.
    fn run_action(&mut self, _action: ActionId, _area: &mut S, _ctx: &mut AreaContext<'_>) -> bool {
        false
    }

    /// Adds what the part knows to the facts that decide which actions can run. As long as
    /// it adds nothing, its actions are off and say so.
    fn facts(&self, _area: &S, _facts: &mut ActionFacts) {}

    /// Cancels the background task `task` if this part started it; `true` if it did.
    fn cancel_task(&mut self, _task: TaskId) -> bool {
        false
    }

    /// Whether a background task of the part runs.
    fn is_busy(&self) -> bool {
        false
    }

    /// Whether the part writes something the window has to wait for before it closes.
    fn is_saving(&self) -> bool {
        false
    }

    /// The runs `gone` of the open project were deleted, or none of those asked for could go
    /// ([`AreaView::runs_removed`](crate::AreaView::runs_removed)): the part forgets them, and
    /// what it read of the runs it reads again.
    fn runs_removed(&mut self, _gone: &[RunId], _area: &mut S, _ctx: &mut AreaContext<'_>) {}

    /// The user answered a question about the free profile. The part takes the answer if it
    /// asked ([`AreaContext::ask_free_profile`]), and else gives it back.
    fn free_profile_answer(
        &mut self,
        reply: FreeProfileReply,
        _area: &mut S,
        _ctx: &mut AreaContext<'_>,
    ) -> Option<FreeProfileReply> {
        Some(reply)
    }
}
