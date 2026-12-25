//! The dialogs over the window: the first start, the question about unsaved changes before
//! closing, the approval of a project from elsewhere, the confirmation of the free profile
//! for one run or one group of runs, the field for a path where the file dialog of the system
//! is not shown, the questions before the window closes while runs or the work of an area go on,
//! and the questions before runs or the older checkpoints of one are deleted.

mod approve;
mod break_off;
mod first_start;
mod free_profile;
mod free_space;
mod live;
mod name_field;
mod path_prompt;
mod remove_runs;
mod unsaved;

pub use approve::{ApproveAnswer, ApproveQuestion, ApproveState, approve_ui, read_only_card};
pub(crate) use approve::{profile_key, profiles_up_to};
pub(crate) use break_off::{BreakOff, break_off_ui};
pub use first_start::{FirstStart, FirstStartFacts, LegacyReport, first_start_ui};
pub use free_profile::{
    FreeProfileAnswer, FreeProfileAsk, FreeProfileAskId, FreeProfileGroup, FreeProfileQuestion,
    FreeProfileReply, free_profile_ui,
};
pub(crate) use free_space::{FreeSpaceState, free_space_ui};
pub use live::{CloseRunsAnswer, close_runs_ui, leave_project_ui, stopping_ui};
pub(crate) use name_field::NameField;
pub(crate) use path_prompt::typed_path;
pub use path_prompt::{PromptOnScreen, path_prompt_ui};
pub(crate) use remove_runs::{KeptRun, RemoveRunsAnswer, RemoveRunsState, remove_runs_ui};
pub use unsaved::{UnsavedAnswer, unsaved_question_ui, unsaved_ui};

/// The key under which a question dialog finds that it is asked to come forward.
fn forward_key(id: egui::Id) -> egui::Id {
    id.with("easylabs.forward")
}

/// Asks the question dialog `id` to come to the front in its next frame and to put the
/// keyboard focus on its safe answer again, because the user tried to leave behind it.
pub(crate) fn bring_forward(ctx: &egui::Context, id: egui::Id) {
    ctx.data_mut(|data| data.insert_temp(forward_key(id), true));
    ctx.request_repaint();
}

/// Whether the question dialog `id` was asked to come forward; takes the request.
pub(crate) fn take_forward(ctx: &egui::Context, id: egui::Id) -> bool {
    ctx.data_mut(|data| data.remove_temp::<bool>(forward_key(id)))
        .unwrap_or(false)
}

/// The id of the dialog of the question about unsaved changes numbered `question`.
pub(crate) fn unsaved_dialog_id(question: u64) -> egui::Id {
    egui::Id::unique("easylabs.unsaved").with(question)
}

/// The id of the dialog of the question about the free profile `ask`.
pub(crate) fn free_profile_dialog_id(ask: FreeProfileAskId) -> egui::Id {
    egui::Id::unique("easylabs.free_profile").with(ask)
}

/// The id of the dialog of the question numbered `question` whether a project is approved.
pub(crate) fn approve_dialog_id(question: u64) -> egui::Id {
    egui::Id::unique("easylabs.approve").with(question)
}

/// The id of the dialog of the first start.
pub(crate) fn first_start_dialog_id() -> egui::Id {
    egui::Id::unique("easylabs.first_start")
}

/// The id under which a question about runs, of an area or of the window frame, is asked to
/// come forward. Only one is on screen at a time.
pub(crate) fn run_question_id() -> egui::Id {
    egui::Id::unique("easylabs.run_question")
}

/// The width of a question: at most 420 points, and never wider than the window.
pub(crate) fn question_width(ctx: &egui::Context) -> f32 {
    420.0_f32.min(ctx.content_rect().width() - 40.0)
}
