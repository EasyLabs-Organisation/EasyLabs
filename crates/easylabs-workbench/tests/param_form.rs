//! The form of the parameters of one block: main and advanced, checked input.

mod forms_support;

use easylabs_api::ParamKind;
use easylabs_i18n::Language;
use easylabs_ir::{BlockId, Hardware, ParamValue, SafetyProfile};
use easylabs_workbench::{
    Arg, BlockTexts, FieldEdit, FieldState, LocalizedText, Msg, ParamForm, SourceView, VariantOffer,
};
use forms_support::{formula_loss, linear, params};

fn form(given: &[(&str, ParamValue)], language: Language) -> ParamForm {
    ParamForm::new(&linear(), &params(given), language)
}

fn names(fields: &[easylabs_workbench::ParamField]) -> Vec<&str> {
    fields.iter().map(|field| field.name.as_str()).collect()
}

/// Whether the field is invalid with a message of this key.
fn is_invalid_with(state: &FieldState, key: &str) -> bool {
    matches!(state, FieldState::Invalid(msg) if msg.key() == key)
}

#[test]
fn main_and_advanced_parameters_are_kept_apart_in_the_order_of_the_block() {
    let form = form(&[], Language::En);
    assert_eq!(names(&form.main), ["dim", "bias"]);
    assert_eq!(names(&form.advanced), ["init_scale", "note"]);
    assert!(form.has_advanced());
    assert_eq!(form.main[0].kind, ParamKind::Int);
    assert_eq!(
        form.main[0].summary,
        "How many numbers the layer gives out."
    );
}

#[test]
fn a_block_without_advanced_parameters_has_no_advanced_part() {
    let form = ParamForm::new(&formula_loss(), &params(&[]), Language::En);
    assert!(form.main.is_empty() && form.advanced.is_empty());
    assert!(!form.has_advanced());
}

#[test]
fn stated_values_show_as_set_and_the_rest_as_default() {
    let form = form(&[("dim", ParamValue::Int(32))], Language::En);
    assert_eq!(form.main[0].text, "32");
    assert_eq!(form.main[0].state, FieldState::Set);
    assert_eq!(form.main[1].text, "true");
    assert_eq!(form.main[1].state, FieldState::Default);
    assert_eq!(form.main[1].default_text.as_deref(), Some("true"));
    assert_eq!(form.advanced[0].text, "0.02");
    assert_eq!(form.advanced[0].state, FieldState::Default);
    assert_eq!(form.values(), &params(&[("dim", ParamValue::Int(32))]));
}

#[test]
fn a_required_parameter_that_is_missing_says_so() {
    let form = form(&[], Language::En);
    assert_eq!(form.main[0].text, "");
    assert!(is_invalid_with(
        &form.main[0].state,
        "form.param.empty_required"
    ));
    assert_eq!(form.main[0].default_text, None);
    assert!(!form.is_valid());
}

#[test]
fn a_valid_entry_is_set_and_changes_the_values() {
    let mut form = form(&[("dim", ParamValue::Int(32))], Language::En);
    assert_eq!(form.edit("dim", "64"), FieldEdit::Set(ParamValue::Int(64)));
    assert_eq!(form.main[0].state, FieldState::Set);
    assert_eq!(form.values().get("dim"), Some(&ParamValue::Int(64)));
    assert!(form.is_valid());
}

#[test]
fn an_invalid_entry_stays_in_the_field_and_changes_nothing() {
    let mut form = form(&[("dim", ParamValue::Int(32))], Language::En);
    let before = form.values().clone();
    let edit = form.edit("dim", "abc");
    let expected = Msg::new("form.param.not_whole").with("text", Arg::Text("abc".to_owned()));
    assert_eq!(edit, FieldEdit::Invalid(expected.clone()));
    assert_eq!(form.main[0].text, "abc");
    assert_eq!(form.main[0].state, FieldState::Invalid(expected));
    assert_eq!(form.values(), &before);
    assert!(!form.can_undo(), "an invalid entry is no step");
    assert_eq!(form.edit("dim", "48"), FieldEdit::Set(ParamValue::Int(48)));
    assert_eq!(form.main[0].state, FieldState::Set);
    assert_eq!(form.values().get("dim"), Some(&ParamValue::Int(48)));
}

#[test]
fn a_whole_number_field_refuses_everything_that_is_not_one() {
    let mut form = form(&[("dim", ParamValue::Int(32))], Language::En);
    for text in [
        "1.5",
        "1,5",
        "1e3",
        "2.0",
        "0x10",
        "--3",
        " ",
        "9999999999999999999999",
    ] {
        assert!(
            matches!(form.edit("dim", text), FieldEdit::Invalid(_)),
            "{text:?} was accepted"
        );
        assert_eq!(
            form.values().get("dim"),
            Some(&ParamValue::Int(32)),
            "{text:?}"
        );
    }
    assert_eq!(
        form.edit("dim", " -3 "),
        FieldEdit::Set(ParamValue::Int(-3))
    );
    assert_eq!(form.edit("dim", "+4"), FieldEdit::Set(ParamValue::Int(4)));
}

#[test]
fn a_number_too_large_for_a_whole_number_says_so() {
    let mut form = form(&[("dim", ParamValue::Int(32))], Language::En);
    let FieldEdit::Invalid(msg) = form.edit("dim", "9999999999999999999999") else {
        panic!("accepted");
    };
    assert_eq!(msg.key(), "form.param.too_large");
}

#[test]
fn an_empty_entry_goes_back_to_the_default_where_there_is_one() {
    let mut form = form(
        &[
            ("dim", ParamValue::Int(32)),
            ("init_scale", ParamValue::Float(0.5)),
        ],
        Language::En,
    );
    assert_eq!(form.edit("init_scale", ""), FieldEdit::Reset);
    assert_eq!(form.advanced[0].state, FieldState::Default);
    assert_eq!(form.values().get("init_scale"), None);
    let FieldEdit::Invalid(msg) = form.edit("dim", "  ") else {
        panic!("a required value was cleared");
    };
    assert_eq!(msg.key(), "form.param.empty_required");
    assert_eq!(form.values().get("dim"), Some(&ParamValue::Int(32)));
}

#[test]
fn resetting_puts_the_default_back_into_the_field() {
    let mut form = form(
        &[
            ("dim", ParamValue::Int(32)),
            ("init_scale", ParamValue::Float(0.5)),
        ],
        Language::En,
    );
    assert_eq!(form.reset("init_scale"), FieldEdit::Reset);
    assert_eq!(form.advanced[0].text, "0.02");
    assert_eq!(form.advanced[0].state, FieldState::Default);
    assert_eq!(form.values().get("init_scale"), None);
    let FieldEdit::Invalid(msg) = form.reset("dim") else {
        panic!("a parameter without default was reset");
    };
    assert_eq!(msg.key(), "form.param.no_default");
    assert_eq!(form.values().get("dim"), Some(&ParamValue::Int(32)));
}

#[test]
fn typing_the_default_value_sets_it_explicitly() {
    let mut form = form(&[("dim", ParamValue::Int(32))], Language::En);
    assert_eq!(
        form.edit("init_scale", "0.02"),
        FieldEdit::Set(ParamValue::Float(0.02))
    );
    assert_eq!(
        form.values().get("init_scale"),
        Some(&ParamValue::Float(0.02))
    );
}

#[test]
fn german_numbers_take_a_comma_or_a_point_and_show_a_comma() {
    let mut form = form(&[("dim", ParamValue::Int(32))], Language::De);
    assert_eq!(form.advanced[0].text, "0,02");
    assert_eq!(
        form.edit("init_scale", "0,01"),
        FieldEdit::Set(ParamValue::Float(0.01))
    );
    assert_eq!(
        form.edit("init_scale", "0.03"),
        FieldEdit::Set(ParamValue::Float(0.03))
    );
    assert_eq!(
        form.edit("init_scale", "1,5e-3"),
        FieldEdit::Set(ParamValue::Float(0.0015))
    );
    assert!(matches!(
        form.edit("init_scale", "1,000,5"),
        FieldEdit::Invalid(_)
    ));
    assert!(matches!(
        form.edit("init_scale", "1.000,5"),
        FieldEdit::Invalid(_)
    ));
}

#[test]
fn english_numbers_take_a_point_only() {
    let mut form = form(&[("dim", ParamValue::Int(32))], Language::En);
    assert_eq!(
        form.edit("init_scale", "0.01"),
        FieldEdit::Set(ParamValue::Float(0.01))
    );
    let FieldEdit::Invalid(msg) = form.edit("init_scale", "0,01") else {
        panic!("a decimal comma was taken in English");
    };
    assert_eq!(msg.key(), "form.param.not_a_number");
    assert_eq!(
        form.values().get("init_scale"),
        Some(&ParamValue::Float(0.01))
    );
}

#[test]
fn a_whole_number_typed_into_a_float_field_is_a_float() {
    let mut form = form(&[("dim", ParamValue::Int(32))], Language::En);
    assert_eq!(
        form.edit("init_scale", "1"),
        FieldEdit::Set(ParamValue::Float(1.0))
    );
}

#[test]
fn a_number_that_is_not_finite_is_refused() {
    let mut form = form(&[("dim", ParamValue::Int(32))], Language::En);
    for text in [
        "inf", "-inf", "NaN", "nan", "infinity", "1e999", "-1e999", ".",
    ] {
        assert!(
            matches!(form.edit("init_scale", text), FieldEdit::Invalid(_)),
            "{text:?} was accepted"
        );
    }
    assert_eq!(form.values().get("init_scale"), None);
}

#[test]
fn a_switch_takes_yes_and_no_in_both_languages() {
    let mut form = form(&[("dim", ParamValue::Int(32))], Language::En);
    for (text, value) in [
        ("true", true),
        ("False", false),
        ("yes", true),
        ("NO", false),
        ("ja", true),
        ("Nein", false),
        ("1", true),
        ("0", false),
    ] {
        assert_eq!(
            form.edit("bias", text),
            FieldEdit::Set(ParamValue::Bool(value)),
            "{text:?}"
        );
    }
    let FieldEdit::Invalid(msg) = form.edit("bias", "maybe") else {
        panic!("accepted");
    };
    assert_eq!(msg.key(), "form.param.not_a_switch");
}

#[test]
fn text_is_taken_as_it_is() {
    let mut form = form(&[("dim", ParamValue::Int(32))], Language::En);
    assert_eq!(
        form.edit("note", "  keep my spaces "),
        FieldEdit::Set(ParamValue::Text("  keep my spaces ".to_owned()))
    );
}

#[test]
fn text_over_the_limit_of_the_project_is_refused() {
    let limits = SafetyProfile::Learning
        .limits(&Hardware { memory_mib: 16_384 })
        .graph;
    let mut form = form(&[("dim", ParamValue::Int(32))], Language::En).with_limits(&limits);
    let long = "x".repeat(limits.max_text_bytes + 1);
    let FieldEdit::Invalid(msg) = form.edit("note", &long) else {
        panic!("accepted");
    };
    assert_eq!(msg.key(), "form.param.too_long");
    assert!(matches!(form.edit("note", "short"), FieldEdit::Set(_)));
}

#[test]
fn a_name_the_block_does_not_have_is_refused() {
    let mut form = form(&[("dim", ParamValue::Int(32))], Language::En);
    let FieldEdit::Invalid(msg) = form.edit("nope", "1") else {
        panic!("accepted");
    };
    assert_eq!(msg.key(), "form.param.unknown");
    assert_eq!(form.values(), &params(&[("dim", ParamValue::Int(32))]));
}

#[test]
fn a_stated_value_of_the_wrong_kind_is_shown_but_not_dropped() {
    let given = params(&[("dim", ParamValue::Text("many".to_owned()))]);
    let form = ParamForm::new(&linear(), &given, Language::En);
    assert_eq!(form.main[0].text, "many");
    assert!(is_invalid_with(
        &form.main[0].state,
        "form.param.wrong_kind"
    ));
    assert_eq!(form.values(), &given, "nothing is dropped silently");
}

#[test]
fn a_whole_number_stated_for_a_float_is_shown_as_a_float() {
    let form = form(
        &[
            ("dim", ParamValue::Int(32)),
            ("init_scale", ParamValue::Int(1)),
        ],
        Language::En,
    );
    assert_eq!(form.advanced[0].text, "1.0");
    assert_eq!(form.advanced[0].state, FieldState::Set);
}

#[test]
fn parameters_the_block_does_not_declare_are_listed() {
    let form = form(
        &[
            ("dim", ParamValue::Int(32)),
            ("zeta", ParamValue::Int(1)),
            ("alpha", ParamValue::Int(2)),
        ],
        Language::En,
    );
    assert_eq!(form.unknown, ["alpha", "zeta"]);
    assert_eq!(form.values().len(), 3, "they stay in the values");
}

#[test]
fn the_source_is_the_formula_the_script_or_the_native_block() {
    let native = ParamForm::new(&linear(), &params(&[]), Language::En);
    assert_eq!(
        native.source,
        SourceView::Native {
            block: BlockId::new("std.linear")
        }
    );
    let formula = ParamForm::new(&formula_loss(), &params(&[]), Language::En);
    assert_eq!(
        formula.source,
        SourceView::Formula("mean((prediction - target)^2)".to_owned())
    );
    let mut script = formula_loss();
    script.source = easylabs_api::Source::Script("def f(): pass".to_owned());
    let form = ParamForm::new(&script, &params(&[]), Language::En);
    assert_eq!(form.source, SourceView::Script("def f(): pass".to_owned()));
}

#[test]
fn a_variant_can_be_made_of_a_formula_not_of_compiled_code() {
    let native = ParamForm::new(&linear(), &params(&[]), Language::En);
    assert_eq!(
        native.variant,
        VariantOffer::NotPossible(Msg::new("form.variant.native"))
    );
    let formula = ParamForm::new(&formula_loss(), &params(&[]), Language::En);
    assert_eq!(formula.variant, VariantOffer::Available);
    let mut variant = formula_loss();
    variant.origin = Some(BlockId::new("std.mse"));
    let form = ParamForm::new(&variant, &params(&[]), Language::En);
    assert_eq!(
        form.variant,
        VariantOffer::IsVariantOf(BlockId::new("std.mse"))
    );
}

#[test]
fn the_texts_of_the_block_replace_the_summaries() {
    let texts = BlockTexts {
        params: [(
            "dim".to_owned(),
            LocalizedText {
                en: "Width".to_owned(),
                de: "Breite".to_owned(),
            },
        )]
        .into_iter()
        .collect(),
        ..BlockTexts::default()
    };
    let german = form(&[], Language::De).with_texts(&texts, Language::De);
    assert_eq!(german.main[0].summary, "Breite");
    assert_eq!(
        german.main[1].summary, "Add a bias.",
        "no text: the English summary stays"
    );
    let english = form(&[], Language::En).with_texts(&texts, Language::En);
    assert_eq!(english.main[0].summary, "Width");
}
