//! Numbers in sentences and fields: a tiny loss is not shown as zero, a huge one does not
//! fill the line, a value that is not finite is said in words of the language, and a German
//! `1.000` is not quietly read as one.

use easylabs_i18n::Language;
use easylabs_ir::ParamValue;
use easylabs_workbench::{NumberFault, format_float, parse_decimal, value_text};

#[test]
fn a_tiny_value_is_not_rounded_to_zero() {
    assert_eq!(format_float(1e-10, 8, Language::De), "1,00e-10");
    assert_eq!(format_float(1e-10, 8, Language::En), "1.00e-10");
    assert_eq!(format_float(-3.2e-12, 3, Language::En), "-3.20e-12");
    // A value that keeps a digit stays as it was.
    assert_eq!(format_float(0.004, 3, Language::De), "0,004");
    assert_eq!(format_float(0.0, 3, Language::En), "0.000");
}

#[test]
fn a_huge_value_is_written_short() {
    let text = format_float(1e300, 2, Language::En);
    assert_eq!(text, "1.00e300");
    assert_eq!(format_float(-2.5e40, 0, Language::De), "-2,50e40");
    assert_eq!(format_float(123_456.0, 1, Language::De), "123456,0");
}

#[test]
fn a_value_that_is_not_finite_is_said_in_words() {
    assert_eq!(format_float(f64::INFINITY, 2, Language::De), "unendlich");
    assert_eq!(format_float(f64::INFINITY, 2, Language::En), "infinity");
    assert_eq!(
        format_float(f64::NEG_INFINITY, 2, Language::De),
        "minus unendlich"
    );
    assert_eq!(format_float(f64::NAN, 2, Language::De), "keine Zahl");
    assert_eq!(format_float(f64::NAN, 2, Language::En), "not a number");
    assert_eq!(
        value_text(&ParamValue::Float(f64::NAN), Language::De),
        "keine Zahl"
    );
    assert_eq!(
        value_text(&ParamValue::Float(f64::INFINITY), Language::En),
        "infinity"
    );
}

#[test]
fn a_german_thousands_point_is_not_read_as_a_decimal_point() {
    for text in ["1.000", "12.500", "-250.000", "+1.000"] {
        assert_eq!(
            parse_decimal(text, Language::De),
            Err(NumberFault::Ambiguous),
            "{text:?}"
        );
    }
    // A point that cannot be a thousands separator stays a decimal point.
    assert_eq!(parse_decimal("0.1", Language::De), Ok(0.1));
    // No thousands begin with a zero, and a learning rate is typed like this all the time.
    assert_eq!(parse_decimal("0.001", Language::De), Ok(0.001));
    assert_eq!(parse_decimal("-0.125", Language::De), Ok(-0.125));
    assert_eq!(parse_decimal("0.000", Language::De), Ok(0.0));
    assert_eq!(parse_decimal("1.0001", Language::De), Ok(1.0001));
    assert_eq!(parse_decimal("1000.000", Language::De), Ok(1000.0));
    // In English the point is the decimal point.
    assert_eq!(parse_decimal("1.000", Language::En), Ok(1.0));
}

#[test]
fn a_field_value_reads_back_as_the_same_number() {
    let values = [
        1e-10,
        -7.25e-7,
        0.1,
        1.0 / 3.0,
        2.5,
        1e14,
        123_456_789.123,
        1e300,
        -1e-300,
        0.0,
    ];
    for language in [Language::En, Language::De] {
        for value in values {
            let text = value_text(&ParamValue::Float(value), language);
            assert!(text.len() <= 26, "{text}");
            assert_eq!(parse_decimal(&text, language), Ok(value), "{text}");
        }
    }
}
