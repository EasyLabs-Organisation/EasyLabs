//! Settings take effect at once, without a restart: language, theme, density, size, where
//! the areas are chosen, presets. The first start proposes a language and shows what was
//! taken over from the earlier application.

mod common;

use common::{
    CTRL, PATIENCE, WIDE, fake_core, harness, home, press, save_settings, scratch_folder, services,
    wait_until_idle,
};
use easylabs_egui_kit::testing::region_rect;
use easylabs_egui_kit::{Density as KitDensity, theme_of};
use easylabs_i18n::Language;
use easylabs_workbench::{AppSettings, Arrangement, Navigation, SettingsLoad, ThemeChoice};
use egui::Key;
use egui::accesskit::{Role, Toggled};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT as _, Queryable as _};
use std::time::{Duration, Instant};

fn shown(harness: &Harness<'_, easylabs_gui::App>, label: &str) -> bool {
    harness.query_all_by_label(label).next().is_some()
}

/// Whether the choice `label` of the first start is the one of its row that is chosen.
fn chosen(harness: &Harness<'_, easylabs_gui::App>, label: &str) -> bool {
    let choice = harness.get_by_role_and_label(Role::RadioButton, label);
    choice.accesskit_node().toggled() == Some(Toggled::True)
}

fn open_view(harness: &mut Harness<'_, easylabs_gui::App>, label: &str) {
    harness.get_by_role_and_label(Role::Button, label).click();
    wait_until_idle(harness);
}

/// Clicks `label`, which may stand further down in the menu, and waits until the save of the
/// changed setting has ended.
fn choose(harness: &mut Harness<'_, easylabs_gui::App>, label: &str) {
    pointer(harness, Role::Button, label);
}

/// Opens the part of the menu that is folded away under `title`.
fn unfold(harness: &mut Harness<'_, easylabs_gui::App>, title: &str) {
    pointer(harness, Role::DisclosureTriangle, title);
}

fn pointer(harness: &mut Harness<'_, easylabs_gui::App>, role: Role, label: &str) {
    harness.get_by_role_and_label(role, label).scroll_to_me();
    wait_until_idle(harness);
    harness.get_by_role_and_label(role, label).click();
    wait_until_idle(harness);
}

#[test]
fn a_new_language_changes_every_text_at_once() {
    let scratch = scratch_folder("language");
    save_settings(&scratch, |settings| {
        settings.workspace.navigation = Navigation::TopBar;
    });
    let mut harness = harness(services(fake_core(Duration::ZERO), &scratch), WIDE);
    for english in ["View", "Search", "Design", "Ready", "Learn and begin"] {
        assert!(shown(&harness, english), "{english}");
    }
    open_view(&mut harness, "View");
    choose(&mut harness, "Deutsch");
    assert_eq!(harness.state().language(), Language::De);
    for german in [
        "Ansicht",
        "Suchen",
        "Entwerfen",
        "Bereit",
        "Lernen und loslegen",
        "Sprache",
    ] {
        assert!(shown(&harness, german), "{german}");
    }
    for english in [
        "View",
        "Search",
        "Design",
        "Ready",
        "Learn and begin",
        "Language",
    ] {
        assert!(!shown(&harness, english), "{english} is left");
    }
    wait_until_idle(&mut harness);
    match AppSettings::load(&home(&scratch)) {
        SettingsLoad::Loaded(saved) => assert_eq!(saved.language, Some(Language::De)),
        other => panic!("the settings were not saved: {other:?}"),
    }
}

#[test]
fn theme_density_size_and_navigation_apply_at_once() {
    let scratch = scratch_folder("look");
    save_settings(&scratch, |settings| {
        settings.workspace.navigation = Navigation::TopBar;
    });
    let mut harness = harness(services(fake_core(Duration::ZERO), &scratch), WIDE);
    assert!(theme_of(&harness.ctx).is_dark());
    open_view(&mut harness, "View");
    choose(&mut harness, "Light");
    assert!(!theme_of(&harness.ctx).is_dark());
    // What fewer people change is folded away.
    assert!(!shown(&harness, "Compact"));
    unfold(&mut harness, "More options");
    choose(&mut harness, "Compact");
    assert_eq!(
        theme_of(&harness.ctx).settings().density,
        KitDensity::COMPACT
    );
    choose(&mut harness, "150 %");
    assert!((harness.ctx.zoom_factor() - 1.5).abs() < 1e-3);
    choose(&mut harness, "In a bar on the left");
    assert!(region_rect(&harness, "Areas").is_some(), "the bar is shown");
}

/// The sizes are read from the smallest to the largest, so all of them stand in one row.
#[test]
fn the_sizes_in_the_menu_stand_in_one_row() {
    for (language, view) in [(Language::En, "View"), (Language::De, "Ansicht")] {
        let scratch = scratch_folder(&format!("size-row-{language:?}"));
        save_settings(&scratch, |settings| settings.language = Some(language));
        let mut harness = harness(services(fake_core(Duration::ZERO), &scratch), WIDE);
        open_view(&mut harness, view);
        let tops = ["75 %", "100 %", "125 %", "150 %", "200 %"].map(|size| {
            let size = harness.get_by_role_and_label(Role::Button, size);
            size.rect().top()
        });
        let in_one_row = tops.iter().all(|top| (top - tops[0]).abs() < 0.5);
        assert!(in_one_row, "{language:?}: {tops:?}");
    }
}

/// As in a browser, the keys make everything larger and smaller. They choose among the sizes the
/// settings offer, so what the settings show is what the window has, also after the next start.
#[test]
fn ctrl_with_plus_minus_and_zero_changes_the_size_in_the_settings() {
    let scratch = scratch_folder("size-keys");
    save_settings(&scratch, |settings| {
        settings.workspace.navigation = Navigation::TopBar;
    });
    let mut harness = harness(services(fake_core(Duration::ZERO), &scratch), WIDE);
    open_view(&mut harness, "View");
    let steps = [
        (Key::Plus, 125),
        (Key::Equals, 150),
        (Key::Plus, 200),
        (Key::Plus, 200),
        (Key::Minus, 150),
        (Key::Num0, 100),
        (Key::Minus, 75),
        (Key::Minus, 75),
        (Key::Num0, 100),
        (Key::Plus, 125),
    ];
    for (key, percent) in steps {
        press(&mut harness, CTRL, key);
        let settings = harness.state().settings();
        assert_eq!(settings.appearance.scale_percent, percent, "{key:?}");
        let zoom = harness.ctx.zoom_factor();
        assert!(
            (zoom * 100.0 - f32::from(percent)).abs() < 0.1,
            "{key:?}: {zoom}"
        );
        match AppSettings::load(&home(&scratch)) {
            SettingsLoad::Loaded(saved) => assert_eq!(saved.appearance.scale_percent, percent),
            other => panic!("the size was not saved: {other:?}"),
        }
    }
    for (label, chosen) in [("125 %", Toggled::True), ("100 %", Toggled::False)] {
        let size = harness.get_by_role_and_label(Role::Button, label);
        assert_eq!(size.accesskit_node().toggled(), Some(chosen), "{label}");
    }
}

#[test]
fn a_change_is_saved_even_when_no_further_frame_comes() {
    let scratch = scratch_folder("save-at-once");
    save_settings(&scratch, |settings| {
        settings.workspace.navigation = Navigation::TopBar;
    });
    let mut harness = harness(services(fake_core(Duration::ZERO), &scratch), WIDE);
    open_view(&mut harness, "View");
    harness.get_by_role_and_label(Role::Button, "Light").click();
    // The frames of the click and not one more: a window at rest draws nothing else.
    harness.step();
    assert_eq!(
        harness.state().settings().appearance.theme,
        ThemeChoice::Light
    );
    let started = Instant::now();
    loop {
        if let SettingsLoad::Loaded(saved) = AppSettings::load(&home(&scratch))
            && saved.appearance.theme == ThemeChoice::Light
        {
            break;
        }
        assert!(
            started.elapsed() < PATIENCE,
            "the change waits for another frame to be saved"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
    wait_until_idle(&mut harness);
}

#[test]
fn a_preset_sets_its_values_and_each_can_be_changed_after() {
    let scratch = scratch_folder("preset");
    save_settings(&scratch, |settings| {
        settings.workspace.navigation = Navigation::TopBar;
    });
    let mut harness = harness(services(fake_core(Duration::ZERO), &scratch), WIDE);
    open_view(&mut harness, "View");
    unfold(&mut harness, "More options");
    choose(&mut harness, "Dense");
    let settings = harness.state().settings().clone();
    assert_eq!(settings.workspace.navigation, Navigation::Rail);
    assert_eq!(settings.workspace.arrangement, Arrangement::Expert);
    assert_eq!(
        theme_of(&harness.ctx).settings().density,
        KitDensity::COMPACT
    );
    assert!(region_rect(&harness, "Areas").is_some());
    choose(&mut harness, "Simple");
    harness.get_by_label_contains("Own settings");
}

#[test]
fn the_first_start_proposes_the_language_of_the_computer() {
    let scratch = scratch_folder("first-start");
    let services = services(fake_core(Duration::ZERO), &scratch).with_system_language(Language::De);
    let mut harness = harness(services, WIDE);
    harness.get_by_role_and_label(Role::Dialog, "Bevor du loslegst");
    let german = harness.get_by_role_and_label(Role::RadioButton, "Deutsch");
    assert_eq!(german.accesskit_node().toggled(), Some(Toggled::True));
    // The page behind the question greets, dimmed but in view: the greeting stands there once.
    let greetings = harness.query_all_by_role_and_label(Role::Heading, "Willkommen bei EasyLabs");
    assert_eq!(greetings.count(), 1);
    pointer(&mut harness, Role::RadioButton, "English");
    harness.get_by_role_and_label(Role::Dialog, "Before you start");
    pointer(&mut harness, Role::RadioButton, "Deutsch");
    choose(&mut harness, "EasyLabs starten");
    assert!(harness.query_by_label("Bevor du loslegst").is_none());
    assert_eq!(harness.state().settings().language, Some(Language::De));
    wait_until_idle(&mut harness);
    match AppSettings::load(&home(&scratch)) {
        SettingsLoad::Loaded(saved) => assert_eq!(saved.language, Some(Language::De)),
        other => panic!("the choice was not saved: {other:?}"),
    }
}

/// A computer set to light gets a light window from the first start on. It says so only with a
/// frame, as here.
#[test]
fn the_first_start_takes_light_from_a_computer_set_to_it() {
    let scratch = scratch_folder("first-start-light");
    let mut harness = harness(services(fake_core(Duration::ZERO), &scratch), WIDE);
    harness.input_mut().system_theme = Some(egui::Theme::Light);
    harness.run();
    assert_eq!(
        harness.state().settings().appearance.theme,
        ThemeChoice::Light
    );
    assert!(!theme_of(&harness.ctx).is_dark());
}

#[test]
fn without_a_word_of_the_computer_the_first_start_stays_dark() {
    let scratch = scratch_folder("first-start-unsaid");
    let mut harness = harness(services(fake_core(Duration::ZERO), &scratch), WIDE);
    harness.run();
    assert_eq!(
        harness.state().settings().appearance.theme,
        ThemeChoice::Dark
    );
    assert!(theme_of(&harness.ctx).is_dark());
}

/// What the person had chosen before counts for more than how the computer is set.
#[test]
fn the_theme_of_the_earlier_application_goes_before_the_one_of_the_computer() {
    let scratch = scratch_folder("first-start-legacy-dark");
    let old = scratch.join("local").join("KI-Baukasten");
    std::fs::create_dir_all(&old).unwrap();
    std::fs::write(
        old.join("Native-Preferences.json"),
        br#"{"schema": "kb-native-preferences-v1", "expert": false, "english": true,
            "theme": "dark", "scale_percent": 100, "compute": {}}"#,
    )
    .unwrap();
    let services =
        services(fake_core(Duration::ZERO), &scratch).with_legacy_folder(scratch.join("local"));
    let mut harness = harness(services, WIDE);
    harness.input_mut().system_theme = Some(egui::Theme::Light);
    harness.run();
    assert!(chosen(&harness, "Dark"));
    assert_eq!(
        harness.state().settings().appearance.theme,
        ThemeChoice::Dark
    );
}

/// Most people never had the earlier application, and a line about it would only make them
/// wonder what they missed.
#[test]
fn the_first_start_does_not_mention_an_earlier_application_that_was_never_there() {
    let scratch = scratch_folder("legacy-never");
    let services =
        services(fake_core(Duration::ZERO), &scratch).with_legacy_folder(scratch.join("local"));
    let harness = harness(services, WIDE);
    harness.get_by_role_and_label(Role::Dialog, "Before you start");
    let mentioned = harness.query_all_by_label_contains("earlier application");
    assert_eq!(mentioned.count(), 0);
}

#[test]
fn the_first_start_shows_what_was_taken_over() {
    let scratch = scratch_folder("legacy");
    let old = scratch.join("local").join("KI-Baukasten");
    std::fs::create_dir_all(&old).unwrap();
    std::fs::write(
        old.join("Native-Preferences.json"),
        br#"{"schema": "kb-native-preferences-v1", "expert": true, "english": true,
            "theme": "light", "scale_percent": 125,
            "compute": {"schema": "kb-compute-profile-v1", "cpu_logical_budget": 4,
            "ram_mib_budget": 2048, "gpu_percent_requested": 0, "vram_mib_requested": 0,
            "npu_percent_requested": 0}}"#,
    )
    .unwrap();
    let services = services(fake_core(Duration::ZERO), &scratch)
        .with_system_language(Language::De)
        .with_legacy_folder(scratch.join("local"));
    let mut harness = harness(services, WIDE);
    // English, because the earlier application was set to English.
    harness.get_by_role_and_label(Role::Dialog, "Before you start");
    harness.get_by_label("Your settings from the earlier application are filled in already.");
    for taken_over in ["English", "Free (expert)", "Light"] {
        assert!(chosen(&harness, taken_over), "{taken_over}");
    }
    harness.get_by_label("Size");
    harness.get_by_label("125 %");
    harness.get_by_label_contains("Not taken over");
    assert!(
        !theme_of(&harness.ctx).is_dark(),
        "the old theme applies at once"
    );
    choose(&mut harness, "Start EasyLabs");
    assert_eq!(harness.state().settings().language, Some(Language::En));
    assert_eq!(
        harness.state().settings().workspace.arrangement,
        Arrangement::Expert
    );
}

/// The language that came along is the one most people keep: answering with it is an answer too.
#[test]
fn a_first_start_that_keeps_what_was_taken_over_is_not_asked_again() {
    let scratch = scratch_folder("legacy-kept");
    let old = scratch.join("local").join("KI-Baukasten");
    std::fs::create_dir_all(&old).unwrap();
    std::fs::write(
        old.join("Native-Preferences.json"),
        br#"{"schema": "kb-native-preferences-v1", "expert": true, "english": true,
            "theme": "light", "scale_percent": 125, "compute": {}}"#,
    )
    .unwrap();
    let start = || {
        let services = services(fake_core(Duration::ZERO), &scratch)
            .with_system_language(Language::De)
            .with_legacy_folder(scratch.join("local"));
        harness(services, WIDE)
    };
    let mut first = start();
    choose(&mut first, "Start EasyLabs");
    drop(first);
    let SettingsLoad::Loaded(saved) = AppSettings::load(&home(&scratch)) else {
        panic!("nothing was saved");
    };
    assert_eq!(saved.language, Some(Language::En));
    assert_eq!(saved.workspace.arrangement, Arrangement::Expert);
    assert_eq!(saved.appearance.theme, ThemeChoice::Light);
    assert_eq!(saved.appearance.scale_percent, 125);

    let next = start();
    assert!(!shown(&next, "Before you start"), "it asks a second time");
}

/// "Undo" in the settings takes back what was changed there, not the answer to the first start:
/// without a language that would be asked for once more.
#[test]
fn the_first_start_is_nothing_to_undo() {
    let scratch = scratch_folder("first-start-undo");
    let services = services(fake_core(Duration::ZERO), &scratch).with_system_language(Language::En);
    let mut harness = harness(services, WIDE);
    choose(&mut harness, "Start EasyLabs");
    harness.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::Comma);
    wait_until_idle(&mut harness);
    harness.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::Z);
    wait_until_idle(&mut harness);
    assert_eq!(harness.state().settings().language, Some(Language::En));
    choose(&mut harness, "Light");
    harness.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::Z);
    wait_until_idle(&mut harness);
    let settings = harness.state().settings();
    assert_eq!(settings.appearance.theme, ThemeChoice::Dark);
    assert_eq!(settings.language, Some(Language::En));
}

/// The line at the bottom of the window says what helps, not only that it went wrong.
#[test]
fn settings_that_cannot_be_saved_say_what_to_do() {
    let scratch = scratch_folder("not-saved");
    save_settings(&scratch, |settings| {
        settings.workspace.navigation = Navigation::TopBar;
    });
    let mut harness = harness(services(fake_core(Duration::ZERO), &scratch), WIDE);
    let file = home(&scratch).settings_file();
    std::fs::remove_file(&file).unwrap();
    std::fs::create_dir(&file).unwrap();
    open_view(&mut harness, "View");
    choose(&mut harness, "Light");
    let notices = harness.state().notices();
    let said = notices
        .iter()
        .find(|notice| notice.contains("The settings could not be saved (EL-WB-011)."))
        .unwrap_or_else(|| panic!("{notices:?}"));
    assert!(said.contains("Rename or move that folder."), "{said}");
    assert!(file.is_dir(), "what stands there is not touched");
}

#[test]
fn a_damaged_settings_file_is_named_and_left_alone() {
    let scratch = scratch_folder("damaged");
    let home = home(&scratch);
    std::fs::create_dir_all(home.root()).unwrap();
    std::fs::write(home.settings_file(), b"{ not json").unwrap();
    let harness = harness(services(fake_core(Duration::ZERO), &scratch), WIDE);
    assert!(
        harness
            .state()
            .notices()
            .iter()
            .any(|notice| notice.contains("EL-WB-")),
        "{:?}",
        harness.state().notices()
    );
    assert_eq!(
        std::fs::read(home.settings_file()).unwrap(),
        b"{ not json".to_vec()
    );
}
