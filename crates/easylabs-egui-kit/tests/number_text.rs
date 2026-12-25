//! What the kit writes for a number reads back as the number it shows, in both languages
//! and for every size, and what cannot be a number is refused with a reason.

use easylabs_egui_kit::number::{Digits, NumberEntry, NumberError, format_number, parse_number};
use easylabs_i18n::{LANGUAGES, Language};

/// Values across the whole range of `f64`, with both signs and awkward fractions.
fn values() -> Vec<f64> {
    let mut values = vec![0.0, 1.0, 0.1, 1.0 / 3.0, 2.0 / 3.0, 9.999_999, 0.000_099_99];
    for exponent in -300..=300 {
        if exponent % 7 == 0 || (-8..=17).contains(&exponent) {
            for mantissa in [1.0, 1.5, std::f64::consts::E, 9.95] {
                let value = mantissa * 10f64.powi(exponent);
                values.push(value);
                values.push(-value);
            }
        }
    }
    values.push(f64::MIN_POSITIVE);
    values.push(f64::MAX);
    values
}

#[test]
fn an_exact_number_reads_back_as_the_same_value() {
    for language in LANGUAGES {
        for value in values() {
            let text = format_number(value, Digits::Exact, language);
            assert!(text.len() <= 26, "{text}");
            assert_eq!(parse_number(&text, language), Ok(value), "{text}");
        }
    }
}

#[test]
fn a_shortened_number_reads_back_as_what_it_shows() {
    let ways = [
        Digits::Significant(1),
        Digits::Significant(3),
        Digits::Significant(6),
        Digits::Decimals(0),
        Digits::Decimals(2),
        Digits::Decimals(8),
    ];
    for language in LANGUAGES {
        for digits in ways {
            for value in values() {
                let text = format_number(value, digits, language);
                assert!(text.len() <= 26, "{text}");
                let read = parse_number(&text, language)
                    .unwrap_or_else(|error| panic!("{text:?} {error:?}"));
                assert_eq!(format_number(read, digits, language), text, "{value}");
                // Nothing that is not zero is shown as zero.
                if value != 0.0 {
                    assert_ne!(read, 0.0, "{value} shown as {text}");
                }
            }
        }
    }
}

#[test]
fn the_separator_follows_the_language_and_there_are_no_thousands() {
    assert_eq!(format_number(1234.5, Digits::Exact, Language::De), "1234,5");
    assert_eq!(format_number(1234.5, Digits::Exact, Language::En), "1234.5");
    assert_eq!(
        format_number(1234.5, Digits::Decimals(2), Language::De),
        "1234,50"
    );
}

#[test]
fn values_that_are_not_finite_are_words_and_are_not_taken_back() {
    for language in LANGUAGES {
        for value in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            let text = format_number(value, Digits::Significant(3), language);
            assert!(
                text.chars().all(|c| c.is_alphabetic() || c == ' '),
                "{text}"
            );
            assert_eq!(parse_number(&text, language), Err(NumberError::NotANumber));
        }
    }
    assert_eq!(
        format_number(f64::NEG_INFINITY, Digits::Exact, Language::De),
        "minus unendlich"
    );
}

#[test]
fn a_field_keeps_its_value_until_a_number_is_typed() {
    let mut entry = NumberEntry::new(0.001, Language::De);
    assert_eq!(entry.text(), "0,001");
    "1.000".clone_into(entry.text_mut());
    assert_eq!(entry.commit(Language::De), Err(NumberError::Ambiguous));
    assert_eq!(entry.value(), 0.001);
    "2,5e-3".clone_into(entry.text_mut());
    assert_eq!(entry.commit(Language::De), Ok(0.0025));
    assert_eq!(entry.text(), "0,0025");
}
