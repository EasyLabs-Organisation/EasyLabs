//! Helpers shared by the tests of this crate.

#![allow(dead_code)]

use easylabs_egui_kit::{CardContent, KitTexts, Severity};
use easylabs_i18n::{Language, Translator};
use egui::accesskit::Role;
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable as _;

/// A small window, enough for one building block.
pub const SMALL: [f32; 2] = [480.0, 320.0];

/// The texts of the kit in one language, read from the built-in translation.
pub fn texts(language: Language) -> KitTexts {
    let translator = Translator::builtin(language)
        .unwrap_or_else(|error| panic!("the built-in texts do not load: {error}"));
    KitTexts::from_translator(&translator)
}

/// An error card with two actions, as the error presentation hands it over.
pub fn sample_card() -> CardContent {
    CardContent {
        severity: Severity::Error,
        title: "Shapes do not fit".to_owned(),
        what: "\"add_2\" gets two inputs of different width: 128 and 256.".to_owned(),
        why: "The output width of \"ffn_1\" is 256, the shortcut brings 128.".to_owned(),
        fix: "Set the width to 128 or insert an adapter.".to_owned(),
        code: "EL-API-232".to_owned(),
        technical: "add_2: [8, 64, 128] != [8, 64, 256]".to_owned(),
        actions: vec!["Set width to 128".to_owned(), "Insert adapter".to_owned()],
    }
}

/// Presses Tab until the node with `role` and `label` has the keyboard focus. Panics after
/// `max_presses` presses.
pub fn tab_to<S>(harness: &mut Harness<'_, S>, role: Role, label: &str, max_presses: usize) {
    for _ in 0..max_presses {
        if harness
            .query_by_role_and_label(role, label)
            .is_some_and(|node| node.is_focused())
        {
            return;
        }
        harness.key_press(egui::Key::Tab);
        harness.run();
    }
    assert!(
        harness
            .query_by_role_and_label(role, label)
            .is_some_and(|node| node.is_focused()),
        "{role:?} {label:?} did not get the focus after {max_presses} presses of Tab"
    );
}
