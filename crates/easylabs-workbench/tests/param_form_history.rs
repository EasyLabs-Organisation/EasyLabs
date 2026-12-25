//! Undo and redo of the form of the parameters of one block.

mod forms_support;

use easylabs_i18n::Language;
use easylabs_ir::ParamValue;
use easylabs_workbench::{FieldState, ParamForm};
use forms_support::{linear, params};

fn form(given: &[(&str, ParamValue)], language: Language) -> ParamForm {
    ParamForm::new(&linear(), &params(given), language)
}

/// Whether the field is invalid with a message of this key.
fn is_invalid_with(state: &FieldState, key: &str) -> bool {
    matches!(state, FieldState::Invalid(msg) if msg.key() == key)
}
#[test]
fn undo_and_redo_walk_through_the_changes() {
    let mut form = form(&[("dim", ParamValue::Int(32))], Language::En);
    assert!(!form.can_undo() && !form.can_redo());
    form.edit("dim", "64");
    form.finish_edit();
    form.edit("bias", "no");
    assert!(form.can_undo());
    assert!(form.undo());
    assert_eq!(form.values().get("bias"), None);
    assert_eq!(form.main[1].state, FieldState::Default);
    assert_eq!(form.main[1].text, "true");
    assert_eq!(form.values().get("dim"), Some(&ParamValue::Int(64)));
    assert!(form.can_redo());
    assert!(form.redo());
    assert_eq!(form.values().get("bias"), Some(&ParamValue::Bool(false)));
    assert_eq!(form.main[1].text, "false");
    assert!(form.undo() && form.undo());
    assert_eq!(form.values().get("dim"), Some(&ParamValue::Int(32)));
    assert_eq!(form.main[0].text, "32");
    assert!(!form.undo(), "nothing left to take back");
}

#[test]
fn typing_in_one_field_is_one_step_until_the_entry_is_finished() {
    let mut form = form(&[("dim", ParamValue::Int(32))], Language::En);
    for text in ["6", "64", "640"] {
        form.edit("dim", text);
    }
    form.finish_edit();
    form.edit("dim", "128");
    assert!(form.undo());
    assert_eq!(form.values().get("dim"), Some(&ParamValue::Int(640)));
    assert!(form.undo());
    assert_eq!(form.values().get("dim"), Some(&ParamValue::Int(32)));
    assert!(!form.can_undo());
}

#[test]
fn changing_to_another_field_starts_a_new_step() {
    let mut form = form(&[("dim", ParamValue::Int(32))], Language::En);
    form.edit("dim", "64");
    form.edit("bias", "no");
    assert!(form.undo());
    assert_eq!(form.values().get("dim"), Some(&ParamValue::Int(64)));
    assert_eq!(form.values().get("bias"), None);
}

#[test]
fn a_new_change_drops_what_could_be_redone() {
    let mut form = form(&[("dim", ParamValue::Int(32))], Language::En);
    form.edit("dim", "64");
    form.finish_edit();
    assert!(form.undo());
    assert!(form.can_redo());
    form.edit("dim", "16");
    assert!(!form.can_redo());
}

#[test]
fn undo_drops_an_entry_that_was_never_valid() {
    let mut form = form(&[("dim", ParamValue::Int(32))], Language::En);
    form.edit("dim", "64");
    form.finish_edit();
    form.edit("bias", "perhaps");
    assert!(is_invalid_with(
        &form.main[1].state,
        "form.param.not_a_switch"
    ));
    assert!(form.undo());
    assert_eq!(form.main[1].state, FieldState::Default);
    assert_eq!(form.main[1].text, "true");
}

#[test]
fn the_history_keeps_only_as_many_steps_as_allowed() {
    let mut form = form(&[("dim", ParamValue::Int(32))], Language::En).with_history_limit(2);
    for text in ["1", "2", "3", "4"] {
        form.edit("dim", text);
        form.finish_edit();
    }
    assert!(form.undo() && form.undo());
    assert!(!form.undo());
    assert_eq!(form.values().get("dim"), Some(&ParamValue::Int(2)));
}
