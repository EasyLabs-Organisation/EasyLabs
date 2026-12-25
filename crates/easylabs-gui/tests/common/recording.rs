//! An area that stands in for a real one and records what the window asks of it: a
//! document that counts, with undo, a text field, and unsaved changes on request.

use easylabs_gui::{AreaContext, AreaView, UndoTarget};
use easylabs_workbench::{ActionId, Area, PaneKind};
use egui::{TextEdit, Ui};
use std::sync::{Arc, Mutex, MutexGuard};

/// What the recording area saw.
#[derive(Debug, Default)]
pub struct Log {
    /// The value of the counting document.
    pub value: i32,
    /// Whether the area holds unsaved changes.
    pub unsaved: bool,
    /// How often it was asked to save.
    pub saved: usize,
    /// The actions the window handed to it.
    pub actions: Vec<ActionId>,
}

/// The log, shared between the test and the area.
#[derive(Debug, Clone, Default)]
pub struct Shared(Arc<Mutex<Log>>);

impl Shared {
    /// The log, to read or change.
    pub fn get(&self) -> MutexGuard<'_, Log> {
        self.0.lock().unwrap()
    }
}

struct Counter {
    log: Shared,
    done: Vec<i32>,
    undone: Vec<i32>,
}

impl Counter {
    fn add(&mut self) {
        let mut log = self.log.get();
        self.done.push(log.value);
        self.undone.clear();
        log.value += 1;
    }
}

impl UndoTarget for Counter {
    fn can_undo(&self) -> bool {
        !self.done.is_empty()
    }

    fn can_redo(&self) -> bool {
        !self.undone.is_empty()
    }

    fn undo(&mut self) -> bool {
        let Some(before) = self.done.pop() else {
            return false;
        };
        let mut log = self.log.get();
        self.undone.push(log.value);
        log.value = before;
        true
    }

    fn redo(&mut self) -> bool {
        let Some(after) = self.undone.pop() else {
            return false;
        };
        let mut log = self.log.get();
        self.done.push(log.value);
        log.value = after;
        true
    }
}

/// The recording area.
pub struct RecordingArea {
    area: Area,
    log: Shared,
    note: String,
    document: Counter,
}

impl RecordingArea {
    /// A recording area in place of `area`, writing to `log`.
    pub fn new(area: Area, log: &Shared) -> Self {
        Self {
            area,
            log: log.clone(),
            note: String::new(),
            document: Counter {
                log: log.clone(),
                done: Vec::new(),
                undone: Vec::new(),
            },
        }
    }
}

impl AreaView for RecordingArea {
    fn area(&self) -> Area {
        self.area
    }

    fn pane_ui(&mut self, ui: &mut Ui, pane: PaneKind, _ctx: &mut AreaContext<'_>) {
        if pane
            != easylabs_workbench::DockLayout::default_for(self.area, Default::default()).panes()[0]
        {
            ui.label("Other pane");
            return;
        }
        if ui.button("Add one").clicked() {
            self.document.add();
        }
        ui.add(
            TextEdit::singleline(&mut self.note)
                .id_salt("recording.note")
                .hint_text("Note"),
        );
    }

    fn run_action(&mut self, action: ActionId, _ctx: &mut AreaContext<'_>) -> bool {
        let mut log = self.log.get();
        log.actions.push(action);
        if action == ActionId::SaveGraph {
            log.unsaved = false;
            log.saved += 1;
            return true;
        }
        false
    }

    fn history(&mut self) -> Option<&mut dyn UndoTarget> {
        Some(&mut self.document)
    }

    fn has_unsaved(&self) -> bool {
        self.log.get().unsaved
    }
}
