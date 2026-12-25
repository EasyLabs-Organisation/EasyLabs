//! Comparison pictures of the question of the first start and of the settings window: the short
//! list and all settings, light, dark and high contrast, large text, German and English.

mod common;

use common::{
    PROJECTS_NOWHERE, WIDE, fake_core, harness, press, save_settings, scratch_folder, services,
    wait_until_idle,
};
use easylabs_i18n::Language;
use easylabs_workbench::{AppSettings, ThemeChoice};
use egui::{Key, Modifiers};
use egui_kittest::kittest::Queryable as _;
use egui_kittest::{Harness, SnapshotResults};
use std::time::Duration;

type App = easylabs_gui::App;

/// One picture: its name and what it shows.
struct Picture {
    name: &'static str,
    language: Language,
    theme: ThemeChoice,
    text_size: u16,
    all: bool,
    keys: bool,
}

const fn picture(name: &'static str, language: Language, theme: ThemeChoice) -> Picture {
    Picture {
        name,
        language,
        theme,
        text_size: 100,
        all: false,
        keys: false,
    }
}

/// Clicks the control named `label` after bringing it into view; `false` if there is none.
fn click(harness: &mut Harness<'_, App>, label: &str) -> bool {
    if harness.query_by_label(label).is_none() {
        return false;
    }
    harness.get_by_label(label).scroll_to_me();
    harness.run();
    harness.get_by_label(label).click();
    wait_until_idle(harness);
    true
}

fn take(results: &mut SnapshotResults, shown: &Picture) {
    let scratch = scratch_folder("settings-pictures");
    save_settings(&scratch, |settings: &mut AppSettings| {
        settings.language = Some(shown.language);
        settings.appearance.theme = shown.theme;
        settings.appearance.text_size_percent = shown.text_size;
    });
    let services = services(fake_core(Duration::ZERO), &scratch);
    let mut harness = harness(services.with_projects_folder(PROJECTS_NOWHERE), WIDE);
    press(&mut harness, Modifiers::CTRL, Key::Comma);
    let german = shown.language == Language::De;
    if shown.all {
        let label = if german {
            "Alle Einstellungen zeigen"
        } else {
            "Show all settings"
        };
        click(&mut harness, label);
    }
    if shown.keys {
        let (keys, last) = if german {
            ("Tastenkürzel", "Alle Tasten zurück auf Standard")
        } else {
            ("Keys", "All keys back to their defaults")
        };
        if click(&mut harness, keys) && harness.query_by_label(last).is_some() {
            harness.get_by_label(last).scroll_to_me();
            harness.run();
        }
    }
    harness.remove_cursor();
    wait_until_idle(&mut harness);
    common::pictures::compare(results, &mut harness, shown.name);
}

/// What a person sees before anything else, in the language and the look of their computer.
#[test]
fn pictures_of_the_first_start() {
    let mut results = SnapshotResults::new();
    for (name, language, theme) in [
        ("first_start_en", Language::En, egui::Theme::Light),
        ("first_start_dark_de", Language::De, egui::Theme::Dark),
    ] {
        let scratch = scratch_folder("first-start-pictures");
        let services = services(fake_core(Duration::ZERO), &scratch)
            .with_system_language(language)
            .with_projects_folder(PROJECTS_NOWHERE);
        let mut harness = harness(services, WIDE);
        harness.input_mut().system_theme = Some(theme);
        harness.run();
        harness.remove_cursor();
        wait_until_idle(&mut harness);
        common::pictures::compare(&mut results, &mut harness, name);
    }
}

#[test]
fn pictures_of_the_settings_window() {
    use Language::{De, En};
    use ThemeChoice::{Dark, HighContrast, Light};
    let pictures = [
        picture("settings_short_en", En, Light),
        Picture {
            all: true,
            ..picture("settings_all_en", En, Light)
        },
        picture("settings_short_de", De, Light),
        picture("settings_short_dark_de", De, Dark),
        picture("settings_short_high_contrast_de", De, HighContrast),
        Picture {
            text_size: 200,
            ..picture("settings_short_large_text_en", En, Light)
        },
        Picture {
            all: true,
            ..picture("settings_all_dark_de", De, Dark)
        },
        Picture {
            all: true,
            ..picture("settings_all_dark_en", En, Dark)
        },
        Picture {
            all: true,
            keys: true,
            ..picture("settings_keys_dark_de", De, Dark)
        },
    ];
    let mut results = SnapshotResults::new();
    for shown in &pictures {
        take(&mut results, shown);
    }
}
