//! Settings that one project overrides, and the settings that apply in the end.

use super::SettingsSection;
use super::fault::{Faults, SettingFault};
use super::sections::{
    Appearance, AppearancePatch, CanvasPatch, CanvasSettings, WorkspacePatch, WorkspaceSettings,
};
use serde::{Deserialize, Serialize};
use std::path::Path;

/// What one project sets differently from the general settings.
///
/// The overrides are kept in the settings of the user, by project folder, not in the
/// project: they are the user's taste (a larger text, another flow of the graph), and a
/// project that is passed on must not force them on others.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ProjectOverrides {
    /// The appearance.
    #[serde(skip_serializing_if = "AppearancePatch::is_empty")]
    pub appearance: AppearancePatch,
    /// The graph canvas.
    #[serde(skip_serializing_if = "CanvasPatch::is_empty")]
    pub canvas: CanvasPatch,
    /// The way of working.
    #[serde(skip_serializing_if = "WorkspacePatch::is_empty")]
    pub workspace: WorkspacePatch,
}

impl ProjectOverrides {
    /// Whether the project overrides nothing.
    pub fn is_empty(&self) -> bool {
        self.appearance.is_empty() && self.canvas.is_empty() && self.workspace.is_empty()
    }

    /// Drops the overrides of `section`; `true` if there were any. Sections a project
    /// cannot override have none.
    pub fn reset(&mut self, section: SettingsSection) -> bool {
        match section {
            SettingsSection::Appearance => clear(&mut self.appearance),
            SettingsSection::Canvas => clear(&mut self.canvas),
            SettingsSection::Workspace => clear(&mut self.workspace),
            SettingsSection::Language
            | SettingsSection::Layouts
            | SettingsSection::Shortcuts
            | SettingsSection::RecentProjects
            | SettingsSection::Updates => false,
        }
    }

    /// The general sections with these overrides applied.
    pub fn apply(&self, general: &EffectiveSettings) -> EffectiveSettings {
        let mut effective = general.clone();
        self.appearance.apply_to(&mut effective.appearance);
        self.canvas.apply_to(&mut effective.canvas);
        self.workspace.apply_to(&mut effective.workspace);
        effective
    }

    /// The faults the overrides bring in: those of the result that the general settings
    /// do not have themselves, under `prefix`.
    pub(crate) fn faults(
        &self,
        general: &EffectiveSettings,
        prefix: &str,
        found: &mut Vec<SettingFault>,
    ) {
        let before = general.faults("");
        let after = self.apply(general).faults("");
        found.extend(
            after
                .into_iter()
                .filter(|fault| !before.contains(fault))
                .map(|fault| SettingFault {
                    field: format!("{prefix}.{}", fault.field),
                    reason: fault.reason,
                }),
        );
    }
}

fn clear<T: Default + PartialEq>(patch: &mut T) -> bool {
    let had = *patch != T::default();
    *patch = T::default();
    had
}

/// The sections that apply in the end: the general ones, with the overrides of the open
/// project, if there is one.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct EffectiveSettings {
    /// How the interface looks.
    pub appearance: Appearance,
    /// How the graph editor shows a graph.
    pub canvas: CanvasSettings,
    /// How the user works.
    pub workspace: WorkspaceSettings,
}

impl EffectiveSettings {
    /// Every fault of the three sections, under `prefix`.
    pub(crate) fn faults(&self, prefix: &str) -> Vec<SettingFault> {
        let mut found = Vec::new();
        let join = |section: &str| {
            if prefix.is_empty() {
                section.to_owned()
            } else {
                format!("{prefix}.{section}")
            }
        };
        self.appearance
            .faults(&mut Faults::new(join("appearance"), &mut found));
        self.canvas
            .faults(&mut Faults::new(join("canvas"), &mut found));
        self.workspace
            .faults(&mut Faults::new(join("workspace"), &mut found));
        found
    }
}

/// The key of a project folder in the settings: the folder as it was opened.
pub fn project_key(folder: &Path) -> String {
    folder.to_string_lossy().into_owned()
}
