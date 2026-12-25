//! What the user can set: sections, reset per section, overrides per project.

use easylabs_i18n::Language;
use easylabs_theme::{Rgba8, ThemeKind};
use easylabs_workbench::{
    Accent, Animation, AppSettings, AppearancePatch, Arrangement, CanvasPatch, Corners, Density,
    FlowDirection, FontChoice, GridStyle, LegacyImport, Navigation, SettingsSection, ShapeLabels,
    ThemeChoice, WireStyle, WorkspacePatch,
};
use serde_json::json;
use std::path::Path;

fn reread(settings: &AppSettings) -> AppSettings {
    AppSettings::from_json(&settings.to_json().unwrap()).unwrap()
}

#[test]
fn every_choice_survives_the_file() {
    let mut settings = AppSettings {
        language: Some(Language::En),
        ..AppSettings::default()
    };
    let appearance = &mut settings.appearance;
    appearance.theme = ThemeChoice::Light;
    appearance.accent = Accent::Custom(Rgba8::rgb(0x12, 0xAB, 0x34));
    appearance.density = Density::Compact;
    appearance.scale_percent = 125;
    appearance.text_size_percent = 110;
    appearance.font = FontChoice::Named("Atkinson Hyperlegible".to_owned());
    appearance.mono_font = FontChoice::Named("JetBrains Mono".to_owned());
    appearance.corners = Corners::Square;
    appearance.animation = Animation::Reduced;
    let canvas = &mut settings.canvas;
    canvas.flow = FlowDirection::TopToBottom;
    canvas.wires = WireStyle::Angled;
    canvas.grid = GridStyle::Lines;
    canvas.snap_to_grid = false;
    canvas.shapes_on_wires = ShapeLabels::Always;
    canvas.minimap = false;
    canvas.zoom_min_percent = 10;
    canvas.zoom_max_percent = 400;
    canvas.history_limit = 2_000;
    let workspace = &mut settings.workspace;
    workspace.arrangement = Arrangement::Expert;
    workspace.navigation = Navigation::TopBar;
    workspace.explanations = false;
    workspace.recent_limit = 3;
    settings.legacy = LegacyImport::Refused {
        code: "EL-WB-018".to_owned(),
    };

    assert_eq!(reread(&settings), settings);
}

#[test]
fn the_accent_colour_is_written_as_hex_and_must_be_opaque() {
    let mut settings = AppSettings::default();
    settings.appearance.accent = Accent::Custom(Rgba8::rgb(0x12, 0xAB, 0x34));
    let value: serde_json::Value = serde_json::from_slice(&settings.to_json().unwrap()).unwrap();
    assert_eq!(
        value["appearance"]["accent"],
        json!({ "custom": "#12AB34" })
    );

    settings.appearance.accent = Accent::Custom(Rgba8::rgba(1, 2, 3, 4));
    let error = settings.check().unwrap_err();
    assert_eq!(error.code(), "EL-WB-007");
    assert!(error.to_string().contains("appearance.accent"));

    let mut value = serde_json::to_value(AppSettings::default()).unwrap();
    value["appearance"]["accent"] = json!({ "custom": "red" });
    let error = AppSettings::from_json(&serde_json::to_vec(&value).unwrap()).unwrap_err();
    assert_eq!(error.code(), "EL-WB-006");
}

#[test]
fn a_font_needs_a_name() {
    let mut settings = AppSettings::default();
    settings.appearance.font = FontChoice::Named("  ".to_owned());
    assert_eq!(settings.check().unwrap_err().code(), "EL-WB-007");
    settings.appearance.font = FontChoice::Named("Bad\u{7}Font".to_owned());
    assert_eq!(settings.check().unwrap_err().code(), "EL-WB-007");
}

#[test]
fn the_zoom_range_must_be_a_range() {
    let mut settings = AppSettings::default();
    settings.canvas.zoom_min_percent = 200;
    settings.canvas.zoom_max_percent = 200;
    let error = settings.check().unwrap_err();
    assert!(
        error.to_string().contains("canvas.zoom_min_percent"),
        "{error}"
    );
    let faults = settings.faults();
    assert_eq!(faults.len(), 1);
    assert_eq!(faults[0].field, "canvas.zoom_min_percent");
}

#[test]
fn the_theme_choice_names_a_theme_of_the_design() {
    assert_eq!(ThemeChoice::Dark.kind(), ThemeKind::Dark);
    assert_eq!(ThemeChoice::Light.kind(), ThemeKind::Light);
    assert_eq!(ThemeChoice::HighContrast.kind(), ThemeKind::HighContrast);
    assert_eq!(AppSettings::default().appearance.scale().percent(), 100);
}

#[test]
fn reset_puts_back_one_section_only() {
    let mut settings = AppSettings {
        language: Some(Language::De),
        ..AppSettings::default()
    };
    settings.appearance.theme = ThemeChoice::Light;
    settings.appearance.scale_percent = 150;
    settings.canvas.minimap = false;
    settings.workspace.explanations = false;
    settings.recent_projects.push("a".to_owned());

    settings.reset_to(SettingsSection::Appearance, AppSettings::default());
    assert_eq!(settings.appearance, AppSettings::default().appearance);
    assert!(!settings.canvas.minimap, "other sections stay");
    assert_eq!(settings.language, Some(Language::De));

    settings.reset_to(SettingsSection::Canvas, AppSettings::default());
    assert!(settings.canvas.minimap);
    settings.reset_to(SettingsSection::Workspace, AppSettings::default());
    assert!(settings.workspace.explanations);
    settings.reset_to(SettingsSection::RecentProjects, AppSettings::default());
    assert!(settings.recent_projects.is_empty());
    settings.reset_to(SettingsSection::Language, AppSettings::default());
    assert_eq!(settings.language, None);
    assert_eq!(settings, AppSettings::default());
}

#[test]
fn a_project_can_override_single_fields() {
    let mut settings = AppSettings::default();
    settings.appearance.theme = ThemeChoice::Dark;
    settings.canvas.flow = FlowDirection::LeftToRight;
    let project = Path::new("C:\\projects\\tiny");
    {
        let overrides = settings.overrides_mut(project);
        overrides.appearance = AppearancePatch {
            theme: Some(ThemeChoice::HighContrast),
            ..AppearancePatch::default()
        };
        overrides.canvas = CanvasPatch {
            flow: Some(FlowDirection::TopToBottom),
            ..CanvasPatch::default()
        };
        overrides.workspace = WorkspacePatch {
            explanations: Some(false),
            ..WorkspacePatch::default()
        };
    }

    let general = settings.effective(None);
    assert_eq!(general.appearance.theme, ThemeChoice::Dark);
    assert_eq!(general.canvas.flow, FlowDirection::LeftToRight);

    let other = settings.effective(Some(Path::new("C:\\projects\\other")));
    assert_eq!(other, general);

    let here = settings.effective(Some(project));
    assert_eq!(here.appearance.theme, ThemeChoice::HighContrast);
    assert_eq!(here.canvas.flow, FlowDirection::TopToBottom);
    assert!(!here.workspace.explanations);
    assert_eq!(
        here.appearance.scale_percent, general.appearance.scale_percent,
        "fields the project leaves alone follow the general setting"
    );

    // A changed general value shows through where the project does not override it.
    settings.appearance.scale_percent = 175;
    assert_eq!(
        settings.effective(Some(project)).appearance.scale_percent,
        175
    );

    assert_eq!(reread(&settings), settings);
}

#[test]
fn a_project_override_is_written_sparsely() {
    let mut settings = AppSettings::default();
    settings.overrides_mut(Path::new("p")).appearance.density = Some(Density::Spacious);
    let value: serde_json::Value = serde_json::from_slice(&settings.to_json().unwrap()).unwrap();
    assert_eq!(
        value["projects"]["p"],
        json!({ "appearance": { "density": "spacious" } })
    );
}

#[test]
fn reset_of_a_project_section_falls_back_to_the_general_value() {
    let mut settings = AppSettings::default();
    let project = Path::new("p");
    settings.overrides_mut(project).appearance.theme = Some(ThemeChoice::Light);
    settings.overrides_mut(project).canvas.minimap = Some(false);

    assert!(settings.reset_project(project, SettingsSection::Appearance));
    let effective = settings.effective(Some(project));
    assert_eq!(effective.appearance.theme, ThemeChoice::Dark);
    assert!(!effective.canvas.minimap);

    assert!(settings.reset_project(project, SettingsSection::Canvas));
    assert!(
        settings.overrides(project).is_none(),
        "an empty override is removed"
    );
    assert!(!settings.reset_project(project, SettingsSection::Canvas));
}

#[test]
fn an_invalid_project_override_is_refused_with_its_place() {
    let mut settings = AppSettings::default();
    settings
        .overrides_mut(Path::new("p"))
        .appearance
        .scale_percent = Some(500);
    let error = settings.check().unwrap_err();
    assert_eq!(error.code(), "EL-WB-007");
    assert!(
        error
            .to_string()
            .contains("projects.p.appearance.scale_percent"),
        "{error}"
    );

    let mut value = serde_json::to_value(AppSettings::default()).unwrap();
    value["projects"] = json!({ "p": { "appearance": { "glitter": 1 } } });
    let error = AppSettings::from_json(&serde_json::to_vec(&value).unwrap()).unwrap_err();
    assert_eq!(error.code(), "EL-WB-006");
}

#[test]
fn recent_projects_are_kept_newest_first_without_doubles() {
    let mut settings = AppSettings::default();
    settings.workspace.recent_limit = 3;
    for name in ["a", "b", "c", "b", "d"] {
        settings.remember_project(Path::new(name));
    }
    assert_eq!(settings.recent_projects, ["d", "b", "c"]);
    settings.forget_project(Path::new("b"));
    assert_eq!(settings.recent_projects, ["d", "c"]);
}

#[test]
fn more_recent_projects_than_allowed_are_cut_on_load() {
    let mut settings = AppSettings::default();
    settings.workspace.recent_limit = 1;
    settings.recent_projects = vec!["a".to_owned(), "b".to_owned()];
    // A longer list is no fault: saving must still work after the limit was lowered.
    assert!(settings.check().is_ok());
    assert_eq!(reread(&settings).recent_projects, ["a"], "the newest stays");
}

#[test]
fn new_projects_go_to_the_standard_folder_until_another_is_set() {
    let standard = Path::new("standard");
    let mut settings = AppSettings::default();
    assert_eq!(settings.projects_folder_or(standard), standard);
    settings.projects_folder = Some("my work".to_owned());
    let read = reread(&settings);
    assert_eq!(read.projects_folder_or(standard), Path::new("my work"));

    settings.projects_folder = Some("  ".to_owned());
    let error = settings.check().unwrap_err();
    assert_eq!(error.code(), "EL-WB-007");
    assert!(error.to_string().contains("projects_folder"), "{error}");
}

/// Settings written before there was one folder for all projects still count.
#[test]
fn settings_without_a_folder_for_projects_are_read() {
    let mut value = serde_json::to_value(AppSettings::default()).unwrap();
    value.as_object_mut().unwrap().remove("projects_folder");
    let read = AppSettings::from_json(&serde_json::to_vec(&value).unwrap()).unwrap();
    assert_eq!(read, AppSettings::default());
}
