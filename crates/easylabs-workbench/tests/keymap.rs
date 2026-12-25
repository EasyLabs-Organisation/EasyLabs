//! The user changes keys: every key can be changed or removed, a key with two meanings is
//! refused or reported, and the keys that move the focus stay free.

use easylabs_i18n::Language;
use easylabs_workbench::{
    ActionId, ActionRegistry, AppSettings, Area, KeyChord, ShortcutScope, ShortcutSettings,
    action_texts, is_reserved, is_reserved_in,
};

fn chord(text: &str) -> KeyChord {
    KeyChord::parse(text).unwrap()
}

fn registry() -> ActionRegistry {
    ActionRegistry::standard().unwrap()
}

fn settings_with(bindings: serde_json::Value) -> ShortcutSettings {
    let mut value = serde_json::to_value(AppSettings::default()).unwrap();
    value["shortcuts"]["bindings"] = bindings;
    AppSettings::from_json(&serde_json::to_vec(&value).unwrap())
        .unwrap()
        .shortcuts
}

#[test]
fn without_changes_the_keymap_holds_the_standard_keys() {
    let registry = registry();
    let keymap = registry.keymap(&ShortcutSettings::default());
    for spec in registry.specs() {
        assert_eq!(keymap.shortcuts(spec.id), spec.shortcuts.as_slice());
    }
    assert!(keymap.conflicts().is_empty());
    assert!(keymap.ignored().is_empty());
}

#[test]
fn a_changed_key_is_used_and_the_old_one_is_free() {
    let registry = registry();
    let mut settings = ShortcutSettings::default();
    registry
        .rebind(
            &mut settings,
            ActionId::OpenPalette,
            vec![chord("Ctrl+Shift+P")],
        )
        .unwrap();
    let keymap = registry.keymap(&settings);
    let global = ShortcutScope::Global;
    assert_eq!(
        keymap.by_shortcut(&chord("Ctrl+Shift+P"), global),
        Some(ActionId::OpenPalette)
    );
    assert_eq!(keymap.by_shortcut(&chord("Ctrl+K"), global), None);
    assert_eq!(
        keymap.shortcuts(ActionId::OpenPalette),
        [chord("Ctrl+Shift+P")]
    );
    // The change is what the settings file keeps, under the name of the action.
    assert_eq!(
        settings.bindings.get("open_palette"),
        Some(&vec![chord("Ctrl+Shift+P")])
    );
}

#[test]
fn every_action_can_get_another_key_and_lose_it() {
    let registry = registry();
    let free = chord("Ctrl+Alt+F12");
    for id in ActionId::all() {
        let mut settings = ShortcutSettings::default();
        registry
            .rebind(&mut settings, id, vec![free.clone()])
            .unwrap_or_else(|error| panic!("{id:?}: {error}"));
        let keymap = registry.keymap(&settings);
        assert_eq!(keymap.shortcuts(id), std::slice::from_ref(&free), "{id:?}");
        let scope = registry.get(id).unwrap().scope;
        assert_eq!(keymap.by_shortcut(&free, scope), Some(id), "{id:?}");

        registry.rebind(&mut settings, id, Vec::new()).unwrap();
        let keymap = registry.keymap(&settings);
        assert!(keymap.shortcuts(id).is_empty(), "{id:?}");
        assert_eq!(keymap.by_shortcut(&free, scope), None, "{id:?}");
    }
}

#[test]
fn a_key_in_use_is_refused_and_names_the_owner() {
    let registry = registry();
    let mut settings = ShortcutSettings::default();
    let error = registry
        .rebind(&mut settings, ActionId::CheckGraph, vec![chord("Ctrl+Z")])
        .unwrap_err();
    assert_eq!(error.code(), "EL-WB-028");
    assert!(error.to_string().contains("Ctrl+Z"), "{error}");
    assert!(error.to_string().contains("undo"), "{error}");
    assert_eq!(settings, ShortcutSettings::default());

    // A canvas key clashes with a key of the area Design, because the canvas lies in it.
    let error = registry
        .rebind(&mut settings, ActionId::ZoomIn, vec![chord("Ctrl+S")])
        .unwrap_err();
    assert_eq!(error.code(), "EL-WB-028");
}

#[test]
fn the_same_key_in_areas_never_shown_together_is_allowed() {
    let registry = registry();
    let mut settings = ShortcutSettings::default();
    registry
        .rebind(
            &mut settings,
            ActionId::ImportDataset,
            vec![chord("Ctrl+Enter")],
        )
        .unwrap();
    let keymap = registry.keymap(&settings);
    assert_eq!(
        keymap.by_shortcut(&chord("Ctrl+Enter"), ShortcutScope::Area(Area::Data)),
        Some(ActionId::ImportDataset)
    );
    assert_eq!(
        keymap.by_shortcut(&chord("Ctrl+Enter"), ShortcutScope::Area(Area::Train)),
        Some(ActionId::StartRun)
    );
    assert!(keymap.conflicts().is_empty());
}

#[test]
fn the_keys_that_move_the_focus_cannot_be_taken() {
    assert!(is_reserved(&chord("Tab")));
    assert!(is_reserved(&chord("Shift+Tab")));
    assert!(!is_reserved(&chord("Ctrl+Tab")));
    let registry = registry();
    let mut settings = ShortcutSettings::default();
    for text in ["Tab", "Shift+Tab"] {
        let error = registry
            .rebind(&mut settings, ActionId::OpenPalette, vec![chord(text)])
            .unwrap_err();
        assert_eq!(error.code(), "EL-WB-055", "{text}");
        assert!(error.to_string().contains(text), "{error}");
    }
    assert_eq!(settings, ShortcutSettings::default());
}

#[test]
fn a_reserved_key_written_into_the_file_is_not_used_and_is_reported() {
    let registry = registry();
    let settings = settings_with(serde_json::json!({ "open_palette": ["Tab", "Ctrl+P"] }));
    let keymap = registry.keymap(&settings);
    assert_eq!(keymap.shortcuts(ActionId::OpenPalette), [chord("Ctrl+P")]);
    assert_eq!(
        keymap.by_shortcut(&chord("Tab"), ShortcutScope::Global),
        None
    );
    assert_eq!(keymap.ignored(), [(ActionId::OpenPalette, chord("Tab"))]);
}

#[test]
fn a_conflict_written_into_the_file_is_reported_and_settled_the_same_way_each_time() {
    let registry = registry();
    let settings = settings_with(serde_json::json!({ "check_graph": ["Ctrl+Z"] }));
    let keymap = registry.keymap(&settings);
    let conflicts = keymap.conflicts();
    assert_eq!(conflicts.len(), 1);
    assert_eq!(conflicts[0].chord, chord("Ctrl+Z"));
    assert_eq!(conflicts[0].first, ActionId::Undo);
    assert_eq!(conflicts[0].second, ActionId::CheckGraph);
    // The narrower place wins; where only one of them applies, that one is used.
    assert_eq!(
        keymap.by_shortcut(&chord("Ctrl+Z"), ShortcutScope::Area(Area::Design)),
        Some(ActionId::CheckGraph)
    );
    assert_eq!(
        keymap.by_shortcut(&chord("Ctrl+Z"), ShortcutScope::Area(Area::Train)),
        Some(ActionId::Undo)
    );

    let texts = action_texts().unwrap();
    let german = texts.translator(Language::De);
    let message = conflicts[0].message(&german).render(&german);
    assert!(message.contains("Strg+Z"), "{message}");
    assert!(message.contains("Rückgängig"), "{message}");
    assert!(message.contains("Graph prüfen"), "{message}");
    assert!(!message.contains("[missing"), "{message}");
}

#[test]
fn a_binding_for_an_action_this_version_does_not_know_is_kept_and_not_used() {
    let registry = registry();
    let settings = settings_with(serde_json::json!({ "teleport": ["F9"] }));
    assert_eq!(settings.unknown_actions(&registry.bindings()), ["teleport"]);
    let keymap = registry.keymap(&settings);
    assert_eq!(
        keymap.by_shortcut(&chord("F9"), ShortcutScope::Global),
        None
    );
}

#[test]
fn putting_back_the_standard_key_removes_the_change() {
    let registry = registry();
    let mut settings = ShortcutSettings::default();
    registry
        .rebind(&mut settings, ActionId::Undo, vec![chord("Alt+Backspace")])
        .unwrap();
    registry
        .rebind(&mut settings, ActionId::Undo, vec![chord("Ctrl+Z")])
        .unwrap();
    assert_eq!(settings, ShortcutSettings::default());
}

#[test]
fn a_key_given_twice_for_one_action_is_kept_once() {
    let registry = registry();
    let mut settings = ShortcutSettings::default();
    registry
        .rebind(
            &mut settings,
            ActionId::Undo,
            vec![chord("Alt+U"), chord("alt+u"), chord("Ctrl+Z")],
        )
        .unwrap();
    // What is stored passes the check of the settings, which refuses a key listed twice.
    assert_eq!(
        settings.bindings.get("undo"),
        Some(&vec![chord("Alt+U"), chord("Ctrl+Z")])
    );
    let all = AppSettings {
        shortcuts: settings.clone(),
        ..AppSettings::default()
    };
    assert!(all.faults().is_empty(), "{:?}", all.faults());
    let keymap = registry.keymap(&settings);
    assert_eq!(
        keymap.shortcuts(ActionId::Undo),
        [chord("Alt+U"), chord("Ctrl+Z")]
    );
}

#[test]
fn keys_are_labelled_in_the_language_of_the_window() {
    let texts = action_texts().unwrap();
    let german = texts.translator(Language::De);
    let english = texts.translator(Language::En);
    let label = easylabs_workbench::shortcut_label;
    assert_eq!(label(&chord("Ctrl+Shift+Z"), &german), "Strg+Umschalt+Z");
    assert_eq!(label(&chord("Ctrl+Shift+Z"), &english), "Ctrl+Shift+Z");
    assert_eq!(label(&chord("Delete"), &german), "Entf");
    assert_eq!(label(&chord("Alt+ArrowLeft"), &english), "Alt+←");
    assert_eq!(label(&chord("Ctrl+Equals"), &german), "Strg+=");
    assert_eq!(label(&chord("F8"), &german), "F8");
    // Every key EasyLabs knows has a label in both languages.
    for name in easylabs_workbench::KEY_NAMES {
        let chord = KeyChord::new(name, true, true, true).unwrap();
        for translator in [&german, &english] {
            let text = label(&chord, translator);
            assert!(!text.contains("[missing"), "{name}: {text}");
        }
    }
}

/// Enter, Space and Escape work the control, field or dialog in focus. Outside the canvas,
/// which has its own meaning for them, an action cannot take them.
#[test]
fn enter_space_and_escape_stay_with_the_controls_outside_the_canvas() {
    for text in ["Enter", "Space", "Escape", "Shift+Enter"] {
        assert!(
            is_reserved_in(&chord(text), ShortcutScope::Global),
            "{text}"
        );
        assert!(
            is_reserved_in(&chord(text), ShortcutScope::Area(Area::Design)),
            "{text}"
        );
        assert!(
            !is_reserved_in(&chord(text), ShortcutScope::Canvas),
            "{text}"
        );
    }
    assert!(is_reserved_in(&chord("Tab"), ShortcutScope::Canvas));
    assert!(!is_reserved_in(&chord("Ctrl+Enter"), ShortcutScope::Global));
    let registry = registry();
    let mut settings = ShortcutSettings::default();
    let error = registry
        .rebind(&mut settings, ActionId::OpenPalette, vec![chord("Escape")])
        .unwrap_err();
    assert_eq!(error.code(), "EL-WB-055");
    assert_eq!(settings, ShortcutSettings::default());
    registry
        .rebind(
            &mut settings,
            ActionId::Back,
            vec![chord("Escape"), chord("Q")],
        )
        .unwrap();
    let written = settings_with(serde_json::json!({ "open_palette": ["Enter", "Ctrl+P"] }));
    let keymap = registry.keymap(&written);
    assert_eq!(keymap.shortcuts(ActionId::OpenPalette), [chord("Ctrl+P")]);
    assert_eq!(keymap.ignored(), [(ActionId::OpenPalette, chord("Enter"))]);
}
