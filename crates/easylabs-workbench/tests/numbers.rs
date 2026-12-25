//! Numbers as people type them, and as the forms write them back.

use easylabs_i18n::Language;
use easylabs_ir::ParamValue;
use easylabs_workbench::{NumberFault, parse_decimal, parse_whole, value_text};

#[test]
fn decimals_take_the_separator_of_the_language() {
    assert_eq!(parse_decimal("0.1", Language::En), Ok(0.1));
    assert_eq!(parse_decimal("0.1", Language::De), Ok(0.1));
    assert_eq!(parse_decimal("0,1", Language::De), Ok(0.1));
    assert_eq!(
        parse_decimal("0,1", Language::En),
        Err(NumberFault::NotANumber)
    );
}

#[test]
fn signs_exponents_and_bare_parts_are_taken() {
    for (text, value) in [
        ("-0.5", -0.5),
        ("+2", 2.0),
        (".5", 0.5),
        ("5.", 5.0),
        ("1e-3", 0.001),
        ("1E3", 1000.0),
        ("2.5e+2", 250.0),
        ("  3  ", 3.0),
    ] {
        assert_eq!(parse_decimal(text, Language::En), Ok(value), "{text:?}");
    }
    assert_eq!(parse_decimal("1,5e-3", Language::De), Ok(0.0015));
}

#[test]
fn what_is_not_a_plain_number_is_refused() {
    for text in [
        "", " ", ".", "e3", "1e", "1e+", "--1", "1..2", "1.2.3", "1,2,3", "1.000,5", "0x1F",
        "1_000", "inf", "NaN", "infinity", "1 000", "١٢",
    ] {
        assert_eq!(
            parse_decimal(text, Language::De),
            Err(NumberFault::NotANumber),
            "{text:?}"
        );
    }
}

#[test]
fn a_number_that_does_not_fit_is_too_large() {
    assert_eq!(
        parse_decimal("1e999", Language::En),
        Err(NumberFault::TooLarge)
    );
    assert_eq!(
        parse_decimal("-1e999", Language::En),
        Err(NumberFault::TooLarge)
    );
}

#[test]
fn whole_numbers_have_no_fraction_exponent_or_separator() {
    assert_eq!(parse_whole("64"), Ok(64));
    assert_eq!(parse_whole(" -3 "), Ok(-3));
    assert_eq!(parse_whole("+4"), Ok(4));
    for text in ["1.5", "1,5", "2.0", "1e3", "2 000", "2.000", "", "-", "abc"] {
        assert_eq!(parse_whole(text), Err(NumberFault::NotWhole), "{text:?}");
    }
    assert_eq!(parse_whole("9223372036854775807"), Ok(i64::MAX));
    assert_eq!(
        parse_whole("9223372036854775808"),
        Err(NumberFault::TooLarge)
    );
}

#[test]
fn values_are_written_the_way_they_are_read_back() {
    assert_eq!(value_text(&ParamValue::Int(-7), Language::De), "-7");
    assert_eq!(value_text(&ParamValue::Float(0.5), Language::En), "0.5");
    assert_eq!(value_text(&ParamValue::Float(0.5), Language::De), "0,5");
    assert_eq!(value_text(&ParamValue::Float(1.0), Language::En), "1.0");
    assert_eq!(value_text(&ParamValue::Bool(true), Language::De), "true");
    assert_eq!(
        value_text(&ParamValue::Text("a b".to_owned()), Language::De),
        "a b"
    );
    for value in [0.1, 1e-7, 123456.789, -2.5e30, f64::MIN_POSITIVE, 1.0 / 3.0] {
        for language in [Language::En, Language::De] {
            let text = value_text(&ParamValue::Float(value), language);
            assert_eq!(parse_decimal(&text, language), Ok(value), "{text}");
        }
    }
}
