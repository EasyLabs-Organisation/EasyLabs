//! Numbers as people read and type them, in the written form of a language.
//!
//! Every part of EasyLabs that shows a number with a fraction or reads one from a field uses
//! these two functions, so that a number looks the same everywhere and what is shown can be
//! typed back:
//!
//! - [`format_number`] writes a number. English uses a decimal point, German a decimal
//!   comma; neither uses a thousands separator, so `1000` can never be misread. A value too
//!   small to keep a digit, or too large to fit a line, is written with an exponent
//!   (`1.00e-10`, `2.50e40`) instead of `0.000` or three hundred digits. A value that is not
//!   finite is said in words of the language (`infinity`, `keine Zahl`).
//! - [`parse_number`] reads what a person typed. It takes every text [`format_number`]
//!   writes for a finite value and gives back the number that text stands for: with
//!   [`Digits::Exact`] exactly the value that was written.
//!
//! ```
//! use easylabs_i18n::{Language, number::{Digits, format_number, parse_number}};
//!
//! assert_eq!(format_number(0.25, Digits::Exact, Language::De), "0,25");
//! assert_eq!(format_number(1e-10, Digits::Significant(3), Language::En), "1.00e-10");
//! assert_eq!(parse_number("0,25", Language::De), Ok(0.25));
//! ```

use crate::{Language, Translator};

/// How many digits a number is written with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Digits {
    /// As many digits as it takes to read back exactly the same value, and no more. Always
    /// with a fraction or an exponent (`1.0`, not `1`), so that it does not look like a
    /// whole number. For fields a person edits.
    Exact,
    /// This many significant digits (at least one), for values a person reads: a loss, a
    /// rate. A value of a million or more, or below 0.0001, is written with an exponent;
    /// between those, every digit before the separator is kept (`12346`).
    Significant(u8),
    /// This many digits after the decimal separator, as long as that keeps a digit that is
    /// not zero; a value that would show as zero, or that is too large, is written with an
    /// exponent and three significant digits.
    Decimals(u8),
}

/// Why a text is not a number [`parse_number`] takes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NumberError {
    /// The text is not a number in the written form of the language.
    NotANumber,
    /// In German, a point followed by exactly three digits (`1.000`, but not `0.001`): it may
    /// be meant as a thousands separator or as a decimal point, so it is not guessed.
    Ambiguous,
    /// The text is a number, but too large to be used.
    TooLarge,
}

/// The smallest size written without an exponent, when not every digit counts.
const SMALLEST_PLAIN: f64 = 1e-4;
/// The smallest size written with an exponent, when not every digit counts.
const LARGEST_PLAIN: f64 = 1e6;
/// The smallest size written with an exponent by [`Digits::Exact`] and
/// [`Digits::Decimals`].
const LARGEST_EXACT_PLAIN: f64 = 1e15;
/// Significant digits of a value written with an exponent by [`Digits::Decimals`].
const FALLBACK_SIGNIFICANT: usize = 3;

/// `value` written in `language` with `digits`.
pub fn format_number(value: f64, digits: Digits, language: Language) -> String {
    if !value.is_finite() {
        return not_finite(value, language);
    }
    let size = value.abs();
    let written = match digits {
        Digits::Exact => {
            if size == 0.0 || (SMALLEST_PLAIN..LARGEST_EXACT_PLAIN).contains(&size) {
                let plain = format!("{value}");
                if plain.contains('.') {
                    plain
                } else {
                    plain + ".0"
                }
            } else {
                format!("{value:e}")
            }
        }
        Digits::Significant(count) => {
            let count = usize::from(count.max(1));
            // Rounded first, so that a value that rounds up to the next power of ten (9.996
            // to 10.0) is written like that power, and reads back as the same text.
            let rounded = scientific(value, count);
            let size = rounded.parse::<f64>().map_or(size, f64::abs);
            if size == 0.0 {
                "0".to_owned()
            } else if (SMALLEST_PLAIN..LARGEST_PLAIN).contains(&size) {
                let magnitude = size.log10().floor() as i32;
                let decimals = (count as i32 - 1 - magnitude).max(0) as usize;
                format!("{value:.decimals$}")
            } else {
                rounded
            }
        }
        Digits::Decimals(decimals) => {
            let decimals = usize::from(decimals);
            let fixed = format!("{value:.decimals$}");
            let shows_a_digit = fixed.bytes().any(|byte| matches!(byte, b'1'..=b'9'));
            if size == 0.0 || (shows_a_digit && size < LARGEST_EXACT_PLAIN) {
                fixed
            } else {
                scientific(value, FALLBACK_SIGNIFICANT)
            }
        }
    };
    in_language(written, language)
}

/// `value` with an exponent and `count` significant digits: `1.00e-10`. A value that would
/// round up past the largest `f64` is cut instead, so that the text stays a number.
fn scientific(value: f64, count: usize) -> String {
    let decimals = count - 1;
    let rounded = format!("{value:.decimals$e}");
    if rounded.parse::<f64>().is_ok_and(f64::is_finite) {
        return rounded;
    }
    let long = format!("{value:.16e}");
    let (mantissa, exponent) = long.split_once('e').unwrap_or((&long, "0"));
    let keep = mantissa
        .find('.')
        .map_or(mantissa.len(), |point| point + 1 + decimals);
    let mantissa = mantissa[..keep.min(mantissa.len())].trim_end_matches('.');
    format!("{mantissa}e{exponent}")
}

/// The decimal separator of `language` in place of the point.
fn in_language(written: String, language: Language) -> String {
    match language {
        Language::De => written.replace('.', ","),
        Language::En => written,
    }
}

/// A value that is not finite, in words.
fn not_finite(value: f64, language: Language) -> String {
    let key = if value.is_nan() {
        "number.not_a_number"
    } else if value > 0.0 {
        "number.infinity"
    } else {
        "number.minus_infinity"
    };
    match Translator::builtin(language) {
        Ok(texts) => texts.text(key),
        Err(_) => format!("{value}"),
    }
}

/// The number `text` stands for, as a person types it in `language`.
///
/// The text may have a sign, digits with one decimal separator, and an exponent (`1e-3`).
/// The point always separates the decimals; in German the comma does as well, so `0,1` and
/// `0.1` are the same. Thousands separators are not taken: two separators are refused, and
/// in German a point followed by exactly three digits and nothing else (`1.000`, `12.500`)
/// is refused as [`NumberError::Ambiguous`], unless it begins with a zero (`0.001`), as no
/// thousands do. Words, `inf`, `NaN` and a number too large for a `f64` are refused.
pub fn parse_number(text: &str, language: Language) -> Result<f64, NumberError> {
    let text = text.trim();
    let bytes = text.as_bytes();
    let comma = language == Language::De;
    let signed = usize::from(matches!(bytes.first(), Some(b'+' | b'-')));
    let mut at = signed;
    let (mut digits, mut separators) = (0_usize, 0_usize);
    let mut point = None;
    while let Some(byte) = bytes.get(at) {
        match byte {
            b'0'..=b'9' => digits += 1,
            b'.' => {
                separators += 1;
                point = Some(at);
            }
            b',' if comma => separators += 1,
            _ => break,
        }
        at += 1;
    }
    if digits == 0 || separators > 1 {
        return Err(NumberError::NotANumber);
    }
    let mantissa_end = at;
    if at < bytes.len() {
        at += 1;
        if !matches!(bytes[at - 1], b'e' | b'E') {
            return Err(NumberError::NotANumber);
        }
        if matches!(bytes.get(at), Some(b'+' | b'-')) {
            at += 1;
        }
        let exponent = &bytes[at..];
        if exponent.is_empty() || !exponent.iter().all(u8::is_ascii_digit) {
            return Err(NumberError::NotANumber);
        }
    }
    if let Some(point) = point
        && comma
        && mantissa_end == bytes.len()
    {
        let before = point - signed;
        let after = mantissa_end - point - 1;
        // No thousands begin with a zero: `0.001` is a thousandth, whoever types it.
        let thousands = bytes.get(signed) != Some(&b'0');
        if thousands && (1..=3).contains(&before) && after == 3 {
            return Err(NumberError::Ambiguous);
        }
    }
    let value: f64 = text
        .replace(',', ".")
        .parse()
        .map_err(|_| NumberError::NotANumber)?;
    if value.is_finite() {
        Ok(value)
    } else {
        Err(NumberError::TooLarge)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exact_numbers_keep_a_fraction() {
        assert_eq!(format_number(1.0, Digits::Exact, Language::En), "1.0");
        assert_eq!(format_number(-0.5, Digits::Exact, Language::De), "-0,5");
        assert_eq!(format_number(1e-10, Digits::Exact, Language::En), "1e-10");
        assert_eq!(format_number(1e300, Digits::Exact, Language::De), "1e300");
    }

    #[test]
    fn significant_digits_switch_to_an_exponent_at_the_edges() {
        let three = Digits::Significant(3);
        assert_eq!(format_number(0.012_345, three, Language::En), "0.0123");
        assert_eq!(format_number(2.0, three, Language::De), "2,00");
        assert_eq!(format_number(12_345.6, three, Language::En), "12346");
        assert_eq!(format_number(4.2e-5, three, Language::En), "4.20e-5");
        assert_eq!(format_number(4.2e7, three, Language::De), "4,20e7");
        assert_eq!(format_number(0.0, three, Language::En), "0");
    }

    #[test]
    fn exponents_are_read() {
        assert_eq!(parse_number("1,5e-3", Language::De), Ok(0.0015));
        assert_eq!(parse_number("2.50e40", Language::En), Ok(2.5e40));
        assert_eq!(parse_number("1.000e3", Language::De), Ok(1000.0));
    }
}
