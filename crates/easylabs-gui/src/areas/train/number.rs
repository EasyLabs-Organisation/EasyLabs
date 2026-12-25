//! Numbers as people of each language write them: digit groups, the decimal separator,
//! very small values that never turn into a silent 0, and values that are no number at all.

use easylabs_i18n::Language;

/// Below this size (and above [`LARGE`]) a measured value is written with a power of ten.
const SMALL: f64 = 1e-3;
/// See [`SMALL`].
const LARGE: f64 = 1e6;
/// The digits a measured value keeps.
const SIGNIFICANT: i32 = 4;

/// What kind of value a number is that cannot be drawn on an axis.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NotFinite {
    /// Not a number (NaN).
    Nan,
    /// Larger than any number.
    PlusInfinity,
    /// Smaller than any number.
    MinusInfinity,
}

impl NotFinite {
    /// The kind of `value`, or `None` for a finite number.
    pub fn of(value: f64) -> Option<Self> {
        if value.is_nan() {
            Some(Self::Nan)
        } else if value == f64::INFINITY {
            Some(Self::PlusInfinity)
        } else if value == f64::NEG_INFINITY {
            Some(Self::MinusInfinity)
        } else {
            None
        }
    }

    /// The key of the text that names this kind.
    pub fn key(self) -> &'static str {
        match self {
            Self::Nan => "train.value.nan",
            Self::PlusInfinity => "train.value.plus_infinity",
            Self::MinusInfinity => "train.value.minus_infinity",
        }
    }
}

/// A whole number with its digits in groups of three: `12,400` in English, `12.400` in
/// German.
pub fn count(value: u64, language: Language) -> String {
    let separator = match language {
        Language::En => ',',
        Language::De => '.',
    };
    let digits = value.to_string();
    let mut grouped = String::with_capacity(digits.len() + digits.len() / 3);
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            grouped.push(separator);
        }
        grouped.push(digit);
    }
    grouped
}

/// A finite measured value such as a loss or a learning rate, with about four significant
/// digits and the decimal separator of `language`. A value too small or too large for
/// that is written with a power of ten (`3.000e-7`), so a value that is not 0 never shows
/// as 0. `None` for a value that is not finite: the caller names it in words.
pub fn measured(value: f64, language: Language) -> Option<String> {
    if !value.is_finite() {
        return None;
    }
    let size = value.abs();
    let text = if value == 0.0 {
        "0".to_owned()
    } else if !(SMALL..LARGE).contains(&size) {
        format!("{value:.prec$e}", prec = (SIGNIFICANT - 1) as usize)
    } else {
        let exponent = size.log10().floor() as i32;
        let decimals = (SIGNIFICANT - 1 - exponent).clamp(0, 6) as usize;
        format!("{value:.decimals$}")
    };
    Some(match language {
        Language::En => text,
        Language::De => text.replace('.', ","),
    })
}

/// A share from 0 to 1 as percent, with one decimal where it needs one: `52.5%`, in German
/// `52,5 %`.
pub fn percent(share: f64, language: Language) -> String {
    let text = format!("{}", tenths(share) / 10.0);
    match language {
        Language::En => format!("{text}%"),
        Language::De => format!("{}\u{a0}%", text.replace('.', ",")),
    }
}

/// `share` in tenths of a percent, as [`percent`] shows it: two shares that read the same
/// are the same here.
pub fn tenths(share: f64) -> f64 {
    (share * 1000.0).round()
}

/// A value as it is typed into a field: as short as it can be while it reads back to the
/// same number, with the decimal separator of `language`.
pub fn editable(value: f64, language: Language) -> String {
    let text = format!("{value}");
    match language {
        Language::En => text,
        Language::De => text.replace('.', ","),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_share_is_written_as_people_read_percent() {
        assert_eq!(percent(0.5, Language::En), "50%");
        assert_eq!(percent(0.525, Language::De), "52,5\u{a0}%");
        assert_eq!(percent(2.0 / 3.0, Language::En), "66.7%");
        assert_eq!(percent(1.0, Language::De), "100\u{a0}%");
        assert_eq!(percent(0.0, Language::En), "0%");
    }

    #[test]
    fn counts_are_grouped_by_language() {
        assert_eq!(count(0, Language::En), "0");
        assert_eq!(count(999, Language::De), "999");
        assert_eq!(count(1_240, Language::En), "1,240");
        assert_eq!(count(1_240, Language::De), "1.240");
        assert_eq!(count(12_345_678, Language::De), "12.345.678");
    }

    #[test]
    fn measured_values_keep_four_digits_and_the_separator_of_the_language() {
        assert_eq!(measured(2.0, Language::En).unwrap(), "2.000");
        assert_eq!(measured(0.012_34, Language::De).unwrap(), "0,01234");
        assert_eq!(measured(123.456, Language::De).unwrap(), "123,5");
        assert_eq!(measured(0.0, Language::De).unwrap(), "0");
    }

    #[test]
    fn a_very_small_value_never_becomes_zero() {
        let tiny = measured(3e-7, Language::De).unwrap();
        assert_eq!(tiny, "3,000e-7");
        assert_ne!(measured(1e-300, Language::En).unwrap(), "0");
        assert_eq!(measured(2.5e7, Language::En).unwrap(), "2.500e7");
    }

    #[test]
    fn values_that_are_no_number_are_named_not_written() {
        assert_eq!(measured(f64::NAN, Language::En), None);
        assert_eq!(NotFinite::of(f64::NAN), Some(NotFinite::Nan));
        assert_eq!(NotFinite::of(f64::INFINITY), Some(NotFinite::PlusInfinity));
        assert_eq!(
            NotFinite::of(f64::NEG_INFINITY),
            Some(NotFinite::MinusInfinity)
        );
        assert_eq!(NotFinite::of(1.0), None);
    }

    #[test]
    fn editable_values_read_back() {
        assert_eq!(editable(0.001, Language::De), "0,001");
        assert_eq!(editable(0.05, Language::En), "0.05");
    }
}
