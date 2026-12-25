//! The window an update opened. The program that made the update waits for it: only once a person
//! can see the new window does the new version count. So this window says that it is open as
//! soon as its first pictures were painted, and goes on like every other one once that program has
//! ended. If its version does not count, it closes at once.

use super::App;
use crate::graphics::FIRST_PICTURES;
use easylabs_workbench::{Msg, TaskHandle, TaskPoll};
use egui::ViewportCommand;

/// How far that is.
#[derive(Debug, Default)]
pub(super) enum Arrival {
    /// No frame was drawn yet, or nobody waits for this window.
    #[default]
    Before,
    /// The picture with this number is being drawn, so all before it were painted.
    Drawing(u64),
    /// The program that waits is told, and has to end.
    Telling(TaskHandle<bool>),
    /// This version counts.
    Counts,
    /// This version does not count.
    DoesNotCount,
}

impl App {
    /// Says that this window is open, if a program waits for it; once per frame.
    pub(super) fn arrive(&mut self) {
        let Some(update) = &self.services.self_update else {
            return;
        };
        // A frame that is drawn twice before anybody sees it is one picture.
        if self.ctx.current_pass_index() > 0 {
            return;
        }
        match &self.ui.arrival {
            Arrival::Before if update.is_awaited() => {
                self.ui.arrival = Arrival::Drawing(1);
                self.ctx.request_repaint();
            }
            Arrival::Drawing(picture) if *picture < FIRST_PICTURES => {
                let next = picture + 1;
                self.ui.arrival = Arrival::Drawing(next);
                self.ctx.request_repaint();
            }
            Arrival::Drawing(_) => {
                let (update, version) = (update.clone(), self.services.version.clone());
                let label = Msg::new("task.arrive");
                let task = self
                    .tasks
                    .spawn(label, false, move |_| Ok(update.arrive(&version)));
                self.ui.arrival = Arrival::Telling(task);
            }
            Arrival::Telling(task) => match task.poll() {
                TaskPoll::Running(_) => {}
                TaskPoll::Done(Ok(true)) => self.ui.arrival = Arrival::Counts,
                _ => self.ui.arrival = Arrival::DoesNotCount,
            },
            // Until the window is gone, whatever keeps it.
            Arrival::DoesNotCount => self.ctx.send_viewport_cmd(ViewportCommand::Close),
            Arrival::Before | Arrival::Counts => {}
        }
    }
}
