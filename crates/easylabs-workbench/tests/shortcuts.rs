//! Key bindings the user changes, and the guard against giving one key two meanings.

use easylabs_workbench::{
    AppSettings, Area, Binding, KeyChord, SettingsSection, ShortcutScope, find_conflicts,
};

fn chord(text: &str) -> KeyChord {
    KeyChord::parse(text).unwrap()
}

fn defaults() -> Vec<Binding> {
    vec![
        Binding::new("undo", ShortcutScope::Global, vec![chord("Ctrl+Z")]),
        Binding::new(
            "redo",
            ShortcutScope::Global,
            vec![chord("Ctrl+Y"), chord("Ctrl+Shift+Z")],
        ),
        Binding::new(
            "start_run",
            ShortcutScope::Area(Area::Train),
            vec![chord("Ctrl+Enter")],
        ),
        Binding::new(
            "check_graph",
            ShortcutScope::Area(Area::Design),
            vec![chord("F5")],
        ),
        Binding::new(
            "import_file",
            ShortcutScope::Area(Area::Data),
            vec![chord("Ctrl+I")],
        ),
        Binding::new("inspector", ShortcutScope::Canvas, vec![chord("Ctrl+I")]),
        Binding::new("add_node", ShortcutScope::Canvas, vec![chord("A")]),
    ]
}

#[test]
fn a_chord_is_read_and_written_in_one_form() {
    let read = chord("shift+ctrl+k");
    assert_eq!(read, KeyChord::new("K", true, true, false).unwrap());
    assert_eq!(read.to_string(), "Ctrl+Shift+K");
    assert_eq!(chord("Alt+F4").to_string(), "Alt+F4");
    assert_eq!(chord("ctrl+pageup").to_string(), "Ctrl+PageUp");
    assert_eq!(chord("Escape").to_string(), "Escape");
}

#[test]
fn a_broken_chord_is_refused() {
    for text in [
        "",
        "Ctrl+",
        "+K",
        "Ctrl+Ctrl+K",
        "Hyper+K",
        "Ctrl+Banana",
        "K+Ctrl",
        "Ctrl K",
    ] {
        let error = KeyChord::parse(text).unwrap_err();
        assert_eq!(error.code(), "EL-WB-027", "{text:?}");
    }
}

#[test]
fn scopes_overlap_where_both_keys_could_be_pressed_at_once() {
    use ShortcutScope::{Area as In, Canvas, Global};
    assert!(Global.overlaps(Global));
    assert!(Global.overlaps(In(Area::Data)));
    assert!(In(Area::Data).overlaps(Global));
    assert!(Global.overlaps(Canvas));
    assert!(In(Area::Data).overlaps(In(Area::Data)));
    assert!(!In(Area::Data).overlaps(In(Area::Train)));
    assert!(Canvas.overlaps(In(Area::Design)));
    assert!(In(Area::Design).overlaps(Canvas));
    assert!(!Canvas.overlaps(In(Area::Train)));
}

#[test]
fn the_defaults_here_have_no_conflict() {
    assert!(find_conflicts(&defaults()).is_empty());
}

#[test]
fn the_same_key_twice_in_overlapping_scopes_is_a_conflict() {
    let mut bindings = defaults();
    bindings.push(Binding::new(
        "open_palette",
        ShortcutScope::Global,
        vec![chord("Ctrl+Enter")],
    ));
    let conflicts = find_conflicts(&bindings);
    assert_eq!(conflicts.len(), 1);
    assert_eq!(conflicts[0].chord, chord("Ctrl+Enter"));
    assert_eq!(conflicts[0].first, "start_run");
    assert_eq!(conflicts[0].second, "open_palette");
}

#[test]
fn a_user_binding_replaces_the_default() {
    let mut settings = AppSettings::default();
    settings
        .shortcuts
        .bind(&defaults(), "undo", vec![chord("Alt+Backspace")])
        .unwrap();
    let applied = settings.shortcuts.apply(&defaults());
    let undo = applied
        .iter()
        .find(|binding| binding.action == "undo")
        .unwrap();
    assert_eq!(undo.chords, [chord("Alt+Backspace")]);
    assert!(find_conflicts(&applied).is_empty());

    let read = AppSettings::from_json(&settings.to_json().unwrap()).unwrap();
    assert_eq!(read, settings);
    let value: serde_json::Value = serde_json::from_slice(&settings.to_json().unwrap()).unwrap();
    assert_eq!(
        value["shortcuts"]["bindings"]["undo"],
        serde_json::json!(["Alt+Backspace"])
    );
}

#[test]
fn a_binding_that_takes_a_key_in_use_is_refused_and_names_the_owner() {
    let mut settings = AppSettings::default();
    let error = settings
        .shortcuts
        .bind(&defaults(), "check_graph", vec![chord("Ctrl+Z")])
        .unwrap_err();
    assert_eq!(error.code(), "EL-WB-028");
    assert!(error.to_string().contains("undo"), "{error}");
    assert!(error.to_string().contains("Ctrl+Z"), "{error}");
    assert_eq!(settings.shortcuts, AppSettings::default().shortcuts);

    // The same key in an area that is never open together with the other is allowed.
    settings
        .shortcuts
        .bind(&defaults(), "start_run", vec![chord("F5")])
        .unwrap();
}

#[test]
fn freeing_a_key_first_makes_room_for_it() {
    let mut settings = AppSettings::default();
    settings
        .shortcuts
        .bind(&defaults(), "undo", Vec::new())
        .unwrap();
    settings
        .shortcuts
        .bind(&defaults(), "check_graph", vec![chord("Ctrl+Z")])
        .unwrap();
    let applied = settings.shortcuts.apply(&defaults());
    assert!(find_conflicts(&applied).is_empty());
    let undo = applied
        .iter()
        .find(|binding| binding.action == "undo")
        .unwrap();
    assert!(
        undo.chords.is_empty(),
        "an action may be left without a key"
    );
}

#[test]
fn an_unknown_action_is_refused_when_binding_and_reported_when_loaded() {
    let mut settings = AppSettings::default();
    let error = settings
        .shortcuts
        .bind(&defaults(), "fly", vec![chord("F9")])
        .unwrap_err();
    assert_eq!(error.code(), "EL-WB-029");

    let mut value = serde_json::to_value(AppSettings::default()).unwrap();
    value["shortcuts"]["bindings"] = serde_json::json!({ "teleport": ["F9"] });
    let read = AppSettings::from_json(&serde_json::to_vec(&value).unwrap()).unwrap();
    assert_eq!(read.shortcuts.unknown_actions(&defaults()), ["teleport"]);
    // A binding for an action this version does not know is not used.
    let applied = read.shortcuts.apply(&defaults());
    assert!(applied.iter().all(|binding| binding.action != "teleport"));
}

#[test]
fn a_conflict_written_into_the_file_is_found() {
    let mut value = serde_json::to_value(AppSettings::default()).unwrap();
    value["shortcuts"]["bindings"] = serde_json::json!({ "check_graph": ["Ctrl+Z"] });
    let read = AppSettings::from_json(&serde_json::to_vec(&value).unwrap()).unwrap();
    let conflicts = read.shortcuts.conflicts(&defaults());
    assert_eq!(conflicts.len(), 1);
    assert_eq!(conflicts[0].chord, chord("Ctrl+Z"));
}

#[test]
fn a_broken_chord_in_the_file_is_refused() {
    let mut value = serde_json::to_value(AppSettings::default()).unwrap();
    value["shortcuts"]["bindings"] = serde_json::json!({ "undo": ["Ctrl+Banana"] });
    let error = AppSettings::from_json(&serde_json::to_vec(&value).unwrap()).unwrap_err();
    assert_eq!(error.code(), "EL-WB-006");
}

#[test]
fn reset_one_action_or_all_of_them() {
    let mut settings = AppSettings::default();
    settings
        .shortcuts
        .bind(&defaults(), "undo", vec![chord("Alt+U")])
        .unwrap();
    settings
        .shortcuts
        .bind(&defaults(), "redo", vec![chord("Alt+R")])
        .unwrap();
    assert!(settings.shortcuts.reset_action("undo"));
    assert!(!settings.shortcuts.reset_action("undo"));
    let applied = settings.shortcuts.apply(&defaults());
    let undo = applied
        .iter()
        .find(|binding| binding.action == "undo")
        .unwrap();
    assert_eq!(undo.chords, [chord("Ctrl+Z")]);
    settings.reset_to(SettingsSection::Shortcuts, AppSettings::default());
    assert_eq!(settings.shortcuts, AppSettings::default().shortcuts);
}
