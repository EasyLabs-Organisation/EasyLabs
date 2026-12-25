//! The settings of the user: everything about how EasyLabs looks and works, in one file
//! `settings.json` in the EasyLabs folder.
//!
//! # What can be set
//!
//! - **Language** ([`AppSettings::language`]); none means "ask at the first start".
//! - **Appearance** ([`Appearance`]): theme, accent colour, density, size, text size, fonts,
//!   corners, animation.
//! - **Graph canvas** ([`CanvasSettings`]): flow direction, form of connections, grid,
//!   shapes at connections, minimap, zoom range, levels of detail, length of the undo list.
//! - **Way of working** ([`WorkspaceSettings`]): simple or expert arrangement, rail or top
//!   bar, explanations on or off, length of the recent list.
//! - **Arrangements** ([`SavedLayouts`]): the expert arrangement of each area and named
//!   arrangements of the user's own.
//! - **Keys** ([`ShortcutSettings`]): changed key bindings, guarded against one key with two
//!   meanings.
//! - **Updates** ([`UpdateSettings`]): whether EasyLabs asks for a newer version of itself
//!   when it starts (off unless switched on).
//! - **Views** ([`ViewMemory`]): which view of a graph the area Design shows and how its
//!   view in space is turned.
//! - **Per project** ([`ProjectOverrides`]): appearance, canvas and way of working can differ
//!   for one project; [`AppSettings::effective`] gives what applies.
//!
//! Each section can be put back to its defaults on its own ([`AppSettings::reset_to`]).
//!
//! # Reading is strict
//!
//! A key given twice, a field this version does not know, a value of the wrong kind or out
//! of its range: the file is not used. Such a file stays untouched until the user saves;
//! then it is moved aside as `settings.damaged-<n>.json` and the new file written beside
//! it. A field the file leaves out takes its default.
//!
//! A file of a **newer** version (a higher `schema_version`) is refused as a whole, before
//! its fields are read, and moved aside as `settings.newer-<n>.json` when the user saves.
//! It is not read in part and not written back with its unknown fields, because this
//! version cannot know what those fields mean together with the ones it knows; writing a
//! half-understood file back could keep a value that no longer fits. Nothing of the newer
//! file is lost: it lies beside the new one, and the newer program can be pointed to it.

mod fault;
mod layouts;
mod migrate;
mod projects;
mod sections;
mod shortcuts;
mod store;
mod values;
mod views;

pub use fault::SettingFault;
pub use layouts::{NamedLayout, SavedLayouts};
pub use projects::{EffectiveSettings, ProjectOverrides, project_key};
pub use sections::{
    Appearance, AppearancePatch, CanvasPatch, CanvasSettings, WorkspacePatch, WorkspaceSettings,
};
pub use shortcuts::{
    Binding, KEY_NAMES, KeyChord, ShortcutConflict, ShortcutScope, ShortcutSettings, find_conflicts,
};
pub use store::{SaveReport, SettingsLoad};
pub use values::{
    Accent, Animation, Corners, Density, FlowDirection, FontChoice, GridStyle, Navigation,
    ShapeLabels, ThemeChoice, WireStyle,
};
pub use views::{DesignView, SPACE_PITCH_RANGE, SPACE_YAW_RANGE, ViewMemory};

use crate::{LegacyResult, WbError};
use easylabs_i18n::Language;
use fault::Faults;
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, path::Path};

/// The version of the settings format this program reads and writes.
pub const SETTINGS_SCHEMA_VERSION: u32 = 1;

/// A part of the settings that can be put back to its defaults on its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SettingsSection {
    /// The language.
    Language,
    /// The appearance.
    Appearance,
    /// The graph canvas.
    Canvas,
    /// The way of working.
    Workspace,
    /// The saved arrangements.
    Layouts,
    /// The key bindings.
    Shortcuts,
    /// The list of recent projects.
    RecentProjects,
    /// Whether EasyLabs asks for a newer version of itself.
    Updates,
}

/// Whether the settings of the earlier application were looked at, and with what result.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LegacyImport {
    /// Not looked at yet: the first start will.
    #[default]
    NotChecked,
    /// Taken over.
    Imported,
    /// There were none.
    NothingFound,
    /// They were there but could not be used.
    Refused {
        /// The code of the reason.
        code: String,
    },
}

/// Whether EasyLabs asks for a newer version of itself. Asking only tells: nothing is
/// downloaded or installed.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct UpdateSettings {
    /// Whether EasyLabs asks once when it starts. Off unless the person switches it on;
    /// without it, EasyLabs asks only when the person clicks.
    pub check_at_start: bool,
}

/// The settings of the user.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct AppSettings {
    /// The version of the format the file was written in.
    pub schema_version: u32,
    /// The language of the interface; `None` until the user chose one at the first start.
    /// The interface follows this setting; the language of a project only concerns its
    /// contents.
    pub language: Option<Language>,
    /// How the interface looks.
    pub appearance: Appearance,
    /// How the graph editor shows a graph.
    pub canvas: CanvasSettings,
    /// How the user works.
    pub workspace: WorkspaceSettings,
    /// The saved pane arrangements.
    pub layouts: SavedLayouts,
    /// The changed key bindings.
    pub shortcuts: ShortcutSettings,
    /// What single projects set differently, by project folder ([`project_key`]).
    pub projects: BTreeMap<String, ProjectOverrides>,
    /// The recipe file the area Train showed last in a project, by project folder
    /// ([`project_key`]). It means something only as long as the project has that file.
    pub recipes: BTreeMap<String, String>,
    /// The project folders opened last, the newest first.
    pub recent_projects: Vec<String>,
    /// The folder new projects go to; the one of the window while the person set none.
    pub projects_folder: Option<String>,
    /// Whether the settings of the earlier application were taken over.
    pub legacy: LegacyImport,
    /// Whether EasyLabs asks for a newer version of itself when it starts.
    pub updates: UpdateSettings,
    /// What the views remember: the view of a graph in the area Design and how its view
    /// in space is turned.
    pub views: ViewMemory,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            schema_version: SETTINGS_SCHEMA_VERSION,
            language: None,
            appearance: Appearance::default(),
            canvas: CanvasSettings::default(),
            workspace: WorkspaceSettings::default(),
            layouts: SavedLayouts::default(),
            shortcuts: ShortcutSettings::default(),
            projects: BTreeMap::new(),
            recipes: BTreeMap::new(),
            recent_projects: Vec::new(),
            projects_folder: None,
            legacy: LegacyImport::NotChecked,
            updates: UpdateSettings::default(),
            views: ViewMemory::default(),
        }
    }
}

impl AppSettings {
    /// Every setting that breaks a rule, with its place in the file.
    pub fn faults(&self) -> Vec<SettingFault> {
        let general = self.general();
        let mut found = general.faults("");
        self.layouts.faults(&mut Faults::new("layouts", &mut found));
        self.shortcuts
            .faults(&mut Faults::new("shortcuts", &mut found));
        self.views.faults(&mut Faults::new("views", &mut found));
        for (key, overrides) in &self.projects {
            if key.trim().is_empty() {
                Faults::new("projects", &mut found).add("", "names a project without a folder");
            }
            overrides.faults(&general, &format!("projects.{key}"), &mut found);
        }
        // A list longer than `workspace.recent_limit` is no fault: lowering the limit must
        // not stop the settings from being saved. The list is cut when it is written and
        // read ([`AppSettings::cut_recent_projects`]).
        let mut recent = Faults::new("recent_projects", &mut found);
        if self
            .recent_projects
            .iter()
            .any(|folder| folder.trim().is_empty())
        {
            recent.add("", "lists a project without a folder");
        }
        let folder = self.projects_folder.as_deref();
        if folder.is_some_and(|folder| folder.trim().is_empty()) {
            Faults::new("projects_folder", &mut found).add("", "names no folder");
        }
        found
    }

    /// `Ok` if no setting breaks a rule; otherwise the first fault.
    pub fn check(&self) -> Result<(), WbError> {
        match self.faults().into_iter().next() {
            Some(fault) => Err(fault.into()),
            None => Ok(()),
        }
    }

    /// Puts `section` to what it is in `defaults`; the other sections and the overrides of the
    /// projects stay.
    pub fn reset_to(&mut self, section: SettingsSection, defaults: Self) {
        match section {
            SettingsSection::Language => self.language = defaults.language,
            SettingsSection::Appearance => self.appearance = defaults.appearance,
            SettingsSection::Canvas => self.canvas = defaults.canvas,
            SettingsSection::Workspace => self.workspace = defaults.workspace,
            SettingsSection::Layouts => self.layouts = defaults.layouts,
            SettingsSection::Shortcuts => self.shortcuts = defaults.shortcuts,
            SettingsSection::RecentProjects => self.recent_projects = defaults.recent_projects,
            SettingsSection::Updates => self.updates = defaults.updates,
        }
    }

    /// What applies in the project in `folder`, or in general for `None`.
    pub fn effective(&self, folder: Option<&Path>) -> EffectiveSettings {
        let general = self.general();
        match folder.and_then(|folder| self.overrides(folder)) {
            Some(overrides) => overrides.apply(&general),
            None => general,
        }
    }

    /// The overrides of the project in `folder`, if it has any.
    pub fn overrides(&self, folder: &Path) -> Option<&ProjectOverrides> {
        self.projects.get(&project_key(folder))
    }

    /// The overrides of the project in `folder`, made empty if it has none.
    pub fn overrides_mut(&mut self, folder: &Path) -> &mut ProjectOverrides {
        self.projects.entry(project_key(folder)).or_default()
    }

    /// Drops the overrides of `section` for the project in `folder`; `true` if there were
    /// any. A project left without overrides is removed from the list.
    pub fn reset_project(&mut self, folder: &Path, section: SettingsSection) -> bool {
        let key = project_key(folder);
        let Some(overrides) = self.projects.get_mut(&key) else {
            return false;
        };
        let changed = overrides.reset(section);
        if overrides.is_empty() {
            self.projects.remove(&key);
        }
        changed
    }

    /// Puts `folder` at the top of the recent projects, without doubles, keeping at most
    /// `workspace.recent_limit`.
    pub fn remember_project(&mut self, folder: &Path) {
        let key = project_key(folder);
        self.recent_projects.retain(|known| *known != key);
        self.recent_projects.insert(0, key);
        let limit = usize::try_from(self.workspace.recent_limit).unwrap_or(usize::MAX);
        self.recent_projects.truncate(limit.max(1));
    }

    /// Cuts the recent projects to `workspace.recent_limit` (at least 1); the oldest go.
    pub fn cut_recent_projects(&mut self) {
        let limit = usize::try_from(self.workspace.recent_limit).unwrap_or(usize::MAX);
        self.recent_projects.truncate(limit.max(1));
    }

    /// Removes `folder` from the recent projects, with the recipe file remembered for it.
    pub fn forget_project(&mut self, folder: &Path) {
        let key = project_key(folder);
        self.recent_projects.retain(|known| *known != key);
        self.recipes.remove(&key);
    }

    /// The folder new projects go to: the one the person set, or else `standard`.
    pub fn projects_folder_or<'a>(&'a self, standard: &'a Path) -> &'a Path {
        self.projects_folder.as_deref().map_or(standard, Path::new)
    }

    /// Remembers that the area Train shows the recipe file `file` in the project in `folder`.
    pub fn remember_recipe(&mut self, folder: &Path, file: String) {
        self.recipes.insert(project_key(folder), file);
    }

    /// Takes over what [`import_legacy_settings`](crate::import_legacy_settings) found and
    /// remembers the result. A refused file changes nothing but the record.
    pub fn apply_legacy(&mut self, result: &Result<LegacyResult, WbError>) {
        self.legacy = match result {
            Ok(LegacyResult {
                imported: Some(old),
                ..
            }) => {
                self.language = Some(old.language);
                self.workspace.arrangement = old.arrangement;
                self.appearance.theme = old.theme;
                self.appearance.scale_percent = old.scale_percent;
                LegacyImport::Imported
            }
            Ok(LegacyResult { imported: None, .. }) => LegacyImport::NothingFound,
            Err(error) => LegacyImport::Refused {
                code: error.code().to_owned(),
            },
        };
    }

    fn general(&self) -> EffectiveSettings {
        EffectiveSettings {
            appearance: self.appearance.clone(),
            canvas: self.canvas.clone(),
            workspace: self.workspace.clone(),
        }
    }
}
