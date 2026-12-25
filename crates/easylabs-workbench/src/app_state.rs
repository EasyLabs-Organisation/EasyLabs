//! The state of the window: which area is shown, which project is open, which dialogs.

use crate::{Milestone, ProjectInfo, RunId, SettingsSection};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

/// The six areas of the window.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Area {
    /// Templates and recent projects.
    Start,
    /// Graph, inspector and source.
    Design,
    /// The datasets of the project.
    Data,
    /// Recipes, runs and their curves.
    Train,
    /// Runs side by side.
    Compare,
    /// Every block that passed its acceptance check.
    Library,
}

impl Area {
    /// Every area, in the order of the rail.
    pub const ALL: [Area; 6] = [
        Self::Start,
        Self::Design,
        Self::Data,
        Self::Train,
        Self::Compare,
        Self::Library,
    ];

    /// The name of the area as written in files and keys: `start`, `design`, …
    pub const fn name(self) -> &'static str {
        match self {
            Self::Start => "start",
            Self::Design => "design",
            Self::Data => "data",
            Self::Train => "train",
            Self::Compare => "compare",
            Self::Library => "library",
        }
    }

    /// Whether the area can show something without an open project.
    pub const fn works_without_project(self) -> bool {
        matches!(self, Self::Start | Self::Library)
    }
}

/// How the panes of an area are arranged.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Arrangement {
    /// Fixed panes per area; nothing can be moved.
    #[default]
    Simple,
    /// Panes can be moved, split and grouped; the arrangement of each area is saved.
    Expert,
}

/// What an area shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AreaContent {
    /// Its own content.
    Ready,
    /// An empty state with "Open project" and "Create from template", because the area
    /// needs a project and none is open.
    NeedsProject,
}

/// A dialog over the window.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Dialog {
    /// The first start: choose a language, see what was taken over from the earlier
    /// application.
    FirstStart,
    /// The settings, open on a section.
    Settings(SettingsSection),
    /// The components that can be added.
    Components,
    /// "There are unsaved changes" before closing.
    UnsavedChanges,
    /// The confirmation a run in the free profile needs.
    ConfirmFreeProfile,
    /// The command palette.
    Palette,
}

/// An open project and what the window holds of it.
#[derive(Debug, Clone, PartialEq)]
pub struct ProjectSession {
    /// The project as the core described it when it was opened.
    pub info: ProjectInfo,
    /// The graph file shown in the area Design, relative to the project.
    pub graph: Option<String>,
    /// Whether something changed that is not saved yet.
    pub unsaved: bool,
}

impl ProjectSession {
    /// A session on `info`, showing its first graph, with nothing unsaved.
    pub fn new(info: ProjectInfo) -> Self {
        let graph = info.graphs.first().cloned();
        Self {
            info,
            graph,
            unsaved: false,
        }
    }
}

/// The state of the window, without the window.
#[derive(Debug, Clone, PartialEq)]
pub struct AppState {
    /// The area shown.
    pub area: Area,
    /// The arrangement of the panes.
    pub arrangement: Arrangement,
    /// The open project.
    pub project: Option<ProjectSession>,
    /// Whether the window "Try it" is open.
    pub try_out_open: bool,
    /// The run whose model "Try it" is to show next, for example the one Train shows; the
    /// window takes it.
    pub try_out_run: Option<RunId>,
    /// The dialogs, the topmost last.
    pub dialogs: Vec<Dialog>,
    /// What the person got done since the window opened.
    pub milestones: BTreeSet<Milestone>,
    /// Whether the settings are to show their part about other machines when they are drawn
    /// next; the settings window takes it.
    pub show_machines: bool,
    /// How often the machines of the settings changed since the window opened: who shows them
    /// reads them again when this differs from what it saw.
    pub machines_changed: u64,
}

impl AppState {
    /// The state at start: area Start, no project, no dialog.
    pub fn new(arrangement: Arrangement) -> Self {
        Self {
            area: Area::Start,
            arrangement,
            project: None,
            try_out_open: false,
            try_out_run: None,
            dialogs: Vec::new(),
            milestones: BTreeSet::new(),
            show_machines: false,
            machines_changed: 0,
        }
    }

    /// Remembers that the person got `milestone` done.
    pub fn reach(&mut self, milestone: Milestone) {
        self.milestones.insert(milestone);
    }

    /// Shows `area`.
    pub fn go_to(&mut self, area: Area) {
        self.area = area;
    }

    /// What `area` shows now.
    pub fn content_of(&self, area: Area) -> AreaContent {
        if self.project.is_some() || area.works_without_project() {
            AreaContent::Ready
        } else {
            AreaContent::NeedsProject
        }
    }

    /// Opens `session`; a project that was open before is closed.
    pub fn open_project(&mut self, session: ProjectSession) {
        self.project = Some(session);
    }

    /// Closes the open project and returns it.
    pub fn close_project(&mut self) -> Option<ProjectSession> {
        self.try_out_open = false;
        self.try_out_run = None;
        self.project.take()
    }

    /// Opens "Try it", from any area, if a project is open; says whether it is open.
    pub fn open_try_out(&mut self) -> bool {
        if self.project.is_some() {
            self.try_out_open = true;
        }
        self.try_out_open
    }

    /// Puts `dialog` on top; a dialog that is open already moves to the top.
    pub fn open_dialog(&mut self, dialog: Dialog) {
        self.dialogs.retain(|open| *open != dialog);
        self.dialogs.push(dialog);
    }

    /// The topmost dialog.
    pub fn top_dialog(&self) -> Option<&Dialog> {
        self.dialogs.last()
    }

    /// Closes the topmost dialog and returns it.
    pub fn close_top_dialog(&mut self) -> Option<Dialog> {
        self.dialogs.pop()
    }

    /// Closes `dialog` wherever it is; `false` if it was not open.
    pub fn close_dialog(&mut self, dialog: &Dialog) -> bool {
        let before = self.dialogs.len();
        self.dialogs.retain(|open| open != dialog);
        self.dialogs.len() != before
    }

    /// The user wants to close the window. `true` if it may close now; with unsaved
    /// changes, the question [`Dialog::UnsavedChanges`] opens instead.
    pub fn request_close(&mut self) -> bool {
        if self.project.as_ref().is_some_and(|project| project.unsaved) {
            self.open_dialog(Dialog::UnsavedChanges);
            false
        } else {
            true
        }
    }
}
