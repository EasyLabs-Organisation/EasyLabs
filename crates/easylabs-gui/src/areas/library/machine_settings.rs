//! The settings of the area in the section "Computer": the time limit of the
//! detection, the share of memory a need may take before it counts as tight, and the safety
//! profile whose bounds apply to catalogs and downloads. Free asks first.

use super::{Command, Library, settings::profile_name, widgets, words::Words};
use easylabs_ir::SafetyProfile;
use egui::{DragValue, Ui};

/// Draws the settings; a change becomes a command that saves it.
pub(crate) fn show(
    ui: &mut Ui,
    library: &mut Library,
    words: &Words<'_>,
    commands: &mut Vec<Command>,
) {
    let mut settings = library.settings.clone();
    ui.horizontal_wrapped(|ui| {
        let label = ui.label(words.t("settings.detect_seconds"));
        ui.add(
            DragValue::new(&mut settings.detect_seconds)
                .range(1..=u64::MAX)
                .suffix(" s"),
        )
        .labelled_by(label.id);
    });
    ui.horizontal_wrapped(|ui| {
        let label = ui.label(words.t("settings.comfortable"));
        ui.add(
            DragValue::new(&mut settings.comfortable_percent)
                .range(1..=100)
                .suffix(" %"),
        )
        .labelled_by(label.id);
    });
    widgets::quiet(ui, &words.t("settings.bounds"));
    let profiles = [
        SafetyProfile::Learning,
        SafetyProfile::Standard,
        SafetyProfile::Free,
    ]
    .map(|profile| {
        (
            profile,
            words.t(&format!("profile.{}", profile_name(profile))),
        )
    });
    // Free stays marked while its question is open, though the bounds have not changed yet.
    let marked = if library.view.wants_free {
        SafetyProfile::Free
    } else {
        settings.limits_profile
    };
    if let Some(profile) = widgets::choice(ui, marked, &profiles) {
        if profile == SafetyProfile::Free && settings.limits_profile != SafetyProfile::Free {
            library.view.wants_free = true;
        } else {
            library.view.wants_free = false;
            settings.limits_profile = profile;
        }
    }
    if library.view.wants_free {
        let mut understood = false;
        if ui
            .checkbox(&mut understood, words.t("settings.free_confirm"))
            .changed()
            && understood
        {
            library.view.wants_free = false;
            settings.limits_profile = SafetyProfile::Free;
        }
    }
    if settings != library.settings {
        commands.push(Command::Settings(settings));
    }
}
