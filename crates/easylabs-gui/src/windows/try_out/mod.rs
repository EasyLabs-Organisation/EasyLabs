//! The window "Try it": gives an input to the model of a run and shows the answer as it
//! comes, on request of two models beside each other with the same input and the same seed.
//!
//! Nothing here waits: the runs, the models and the start of an answer are read in
//! background tasks, and the pieces of an answer wake the window. An answer stops when the
//! window is closed, another project is opened or the program ends.

pub(crate) mod answer;
mod chances;
mod form;
mod state;
mod view;
pub(crate) mod written;

use super::WindowView;
use crate::{AreaContext, UiTexts};
use easylabs_workbench::{RunId, TaskId};
use egui::Ui;
use state::TryOutState;

/// The width the window opens with: room for two answers beside each other.
const WIDTH: f32 = 680.0;
/// The height the window opens with.
const HEIGHT: f32 = 620.0;

/// The window "Try it".
#[derive(Default)]
pub struct TryOutWindow {
    state: TryOutState,
}

impl std::fmt::Debug for TryOutWindow {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("TryOutWindow")
            .finish_non_exhaustive()
    }
}

impl WindowView for TryOutWindow {
    fn title(&self, texts: &UiTexts) -> String {
        texts.text("window.try_out")
    }

    fn default_width(&self) -> f32 {
        WIDTH
    }

    fn default_height(&self) -> Option<f32> {
        Some(HEIGHT)
    }

    fn update(&mut self, ctx: &mut AreaContext<'_>) {
        self.state.follow(ctx);
    }

    fn ui(&mut self, ui: &mut Ui, ctx: &mut AreaContext<'_>) {
        self.state.remember_window(ui.ctx());
        // The window may have been opened after this frame was looked at.
        self.state.follow(ctx);
        view::window_ui(ui, &mut self.state, ctx);
    }

    fn cancel_task(&mut self, task: TaskId) -> bool {
        self.state.cancel_task(task)
    }

    fn runs_removed(&mut self, gone: &[RunId]) {
        self.state.runs_removed(gone);
    }
}
