//! The part of the settings about the entry of EasyLabs in the menu of the desktop: whether
//! there is one, and the buttons that make it and take it away. Only where EasyLabs has one to
//! make ([`crate::Services::menu_entry`]).
//!
//! What the menu has is read each time the settings open, in the background.

use crate::shell::view_controls::hint;
use crate::{GuiError, MenuEntry, MenuState, UiTexts};
use easylabs_workbench::{CoreFailure, Msg, TaskHandle, TaskPoll, TaskRunner};
use egui::Ui;

/// The part about the menu, held by the settings window between frames.
#[derive(Debug, Default)]
pub struct MenuSection {
    /// What the menu has, once it was read.
    state: Option<MenuState>,
    reading: Option<TaskHandle<MenuState>>,
    /// The change being written, with the text that says it is done.
    changing: Option<(TaskHandle<()>, &'static str)>,
    /// Whether the menu was read, or is being read, since the settings opened or it changed.
    fresh: bool,
    /// Whether the part was drawn since the tasks were looked at last.
    drawn: bool,
}

impl MenuSection {
    /// Whether a change of the menu is being written.
    pub fn writes(&self) -> bool {
        self.changing.is_some()
    }

    /// Makes the entry, or has an entry for another folder start this program.
    pub fn make(&mut self, tasks: &TaskRunner, entry: &MenuEntry) {
        let entry = entry.clone();
        self.change(tasks, "menu.said.made", move || entry.make());
    }

    fn remove(&mut self, tasks: &TaskRunner, entry: &MenuEntry) {
        let entry = entry.clone();
        self.change(tasks, "menu.said.removed", move || entry.remove());
    }

    fn change(
        &mut self,
        tasks: &TaskRunner,
        done: &'static str,
        work: impl FnOnce() -> Result<(), GuiError> + Send + 'static,
    ) {
        if self.writes() {
            return;
        }
        // A save is never held up and never refused.
        let task = tasks.spawn_save(Msg::new("menu.task.change"), move |_| {
            work().map_err(|error| CoreFailure::other(error.code(), error.to_string()))
        });
        self.changing = Some((task, done));
    }

    /// Looks at the tasks of the part, without waiting. Called once per frame before the window
    /// is drawn. Returns the key of the text that says a change is done, or why it is not.
    pub fn poll(&mut self) -> Option<Result<&'static str, CoreFailure>> {
        if !std::mem::take(&mut self.drawn) {
            // The settings are closed: the next time they open, the menu is read again.
            self.fresh = false;
        }
        if let Some(task) = &self.reading {
            match task.poll() {
                TaskPoll::Running(_) => {}
                TaskPoll::Done(answer) => {
                    self.state = answer.ok();
                    self.reading = None;
                }
                TaskPoll::Cancelled | TaskPoll::Collected => self.reading = None,
            }
        }
        let (task, done) = self.changing.as_ref()?;
        let answer = match task.poll() {
            TaskPoll::Running(_) => return None,
            TaskPoll::Done(answer) => Some(answer.map(|()| *done)),
            TaskPoll::Cancelled | TaskPoll::Collected => None,
        };
        self.changing = None;
        // What was read before the change is out of date, also when it came half way.
        self.reading = None;
        self.fresh = false;
        answer
    }

    /// Draws what the menu has and the buttons that change it.
    pub fn ui(&mut self, ui: &mut Ui, texts: &UiTexts, tasks: &TaskRunner, entry: &MenuEntry) {
        self.drawn = true;
        if !self.fresh && !self.writes() {
            self.fresh = true;
            let entry = entry.clone();
            let label = Msg::new("menu.task.read");
            self.reading = Some(tasks.spawn(label, false, move |_| Ok(entry.state())));
        }
        hint(ui, &texts.text("menu.what"));
        // Until it is read, the part offers what it offers most people.
        let (says, make, remove) = match self.state {
            None => (None, Some("menu.make"), false),
            Some(MenuState::Missing) => (Some("menu.missing"), Some("menu.make"), false),
            Some(MenuState::Here) => (Some("menu.here"), None, true),
            Some(MenuState::Elsewhere) => (Some("menu.elsewhere"), Some("menu.take"), true),
        };
        if let Some(says) = says {
            ui.add(egui::Label::new(texts.text(says)).wrap());
        }
        // The buttons stay as they are while something is read or written, so that the keyboard
        // keeps its place. A press that comes too early does no harm: both ways end the same
        // however often they are gone.
        ui.horizontal_wrapped(|ui| {
            if let Some(make) = make {
                let button = ui.button(texts.text(make));
                if button.on_hover_text(texts.text("menu.files")).clicked() {
                    self.make(tasks, entry);
                }
            }
            if remove && ui.button(texts.text("menu.remove")).clicked() {
                self.remove(tasks, entry);
            }
        });
    }
}
