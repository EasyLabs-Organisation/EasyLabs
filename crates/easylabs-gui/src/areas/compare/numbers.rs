//! Numbers as people read them in each language: a decimal comma in German, digits in
//! groups for large numbers, and small values never rounded to 0 without a word.
//!
//! A value that is not finite has no written form here ([`number`] gives `None`): the
//! caller says in words what it is ([`NonFinite`]), so that it is never mistaken for a
//! number.

use easylabs_i18n::Language;

/// The kinds of values that are not numbers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NonFinite {
    /// Not a number (NaN).
    NotANumber,
    /// Larger than every number.
    PlusInfinity,
    /// Smaller than every number.
    MinusInfinity,
}

impl NonFinite {
    /// What `value` is, if it is not finite.
    pub fn of(value: f64) -> Option<Self> {
        if value.is_nan() {
            Some(Self::NotANumber)
        } else if value == f64::INFINITY {
            Some(Self::PlusInfinity)
        } else if value == f64::NEG_INFINITY {
            Some(Self::MinusInfinity)
        } else {
            None
        }
    }

    /// The key of its name in the texts.
    pub fn key(self) -> &'static str {
        match self {
            Self::NotANumber => "compare.value.nan",
            Self::PlusInfinity => "compare.value.plus_infinity",
            Self::MinusInfinity => "compare.value.minus_infinity",
        }
    }
}

/// Below this size (and above [`LARGE`]) a number is written with a power of ten.
const SMALL: f64 = 1e-3;
/// From this size on a number is written with a power of ten.
const LARGE: f64 = 1e7;
/// From this size on the digits before the separator are put in groups of three.
const GROUPED_FROM: f64 = 10_000.0;
/// From this size on [`full`] and [`set_apart`] write a number without a power of ten.
const PLAIN_FROM: f64 = 1e-5;

/// `value` with about four significant digits in the written form of `language`, or
/// `None` if it is not finite. A very small value is written with a power of ten
/// (`1.2e-7`), never as `0`.
pub fn number(value: f64, language: Language) -> Option<String> {
    if !value.is_finite() {
        return None;
    }
    if value == 0.0 {
        return Some("0".to_owned());
    }
    let magnitude = value.abs();
    let plain = if !(SMALL..LARGE).contains(&magnitude) {
        let written = format!("{value:.2e}");
        let (mantissa, exponent) = written.split_once('e').unwrap_or((&written, "0"));
        format!("{}e{exponent}", trim_zeros(mantissa))
    } else {
        // The digits before the point: 0 for 2.3, -2 for 0.0123.
        let digits = magnitude.log10().floor() as i32;
        let decimals = usize::try_from((3 - digits).clamp(0, 10)).unwrap_or(0);
        trim_zeros(&format!("{value:.decimals$}")).to_owned()
    };
    Some(localize(&plain, magnitude >= GROUPED_FROM, language))
}

/// `value` with every digit it has, in the written form of `language`, for whoever needs the
/// number behind a short one; `None` if it is not finite.
pub fn full(value: f64, language: Language) -> Option<String> {
    if !value.is_finite() {
        return None;
    }
    let magnitude = value.abs();
    let plain = if magnitude == 0.0 || (PLAIN_FROM..1e15).contains(&magnitude) {
        format!("{value}")
    } else {
        format!("{value:e}")
    };
    Some(localize(&plain, false, language))
}

/// Like [`number`], with a `+` before a value above 0, for differences.
pub fn signed(value: f64, language: Language) -> Option<String> {
    let written = number(value, language)?;
    Some(if value > 0.0 {
        format!("+{written}")
    } else {
        written
    })
}

/// A count or a step in the written form of `language`: `12,345` or `12.345`.
pub fn whole(value: u64, language: Language) -> String {
    localize(&value.to_string(), value as f64 >= GROUPED_FROM, language)
}

/// A share from 0 to 1 as percent: `95%`, in German `95 %`.
pub fn percent(share: f64, language: Language) -> String {
    let written = number(share * 100.0, language).unwrap_or_else(|| "?".to_owned());
    match language {
        Language::En => format!("{written}%"),
        Language::De => format!("{written}\u{a0}%"),
    }
}

/// The decimals a column with these `values` is written with ([`fixed`]): enough for four
/// digits of the largest, and for four digits or four decimals of the smallest. A value that is
/// written with a power of ten, or is no number, does not count.
pub fn decimals_of(values: impl IntoIterator<Item = f64>) -> usize {
    let plain: Vec<f64> = values
        .into_iter()
        .map(f64::abs)
        .filter(|size| (SMALL..LARGE).contains(size))
        .collect();
    let largest = plain.iter().copied().reduce(f64::max);
    let smallest = plain.iter().copied().reduce(f64::min);
    let decimals = largest.zip(smallest).map_or(0, |(largest, smallest)| {
        (3 - power(largest)).max((3 - power(smallest)).min(4))
    });
    usize::try_from(decimals).unwrap_or(0)
}

/// The decimals it takes to see two digits of `difference` between two numbers, and never more
/// than six.
pub fn decimals_showing(difference: f64) -> usize {
    usize::try_from((1 - power(difference)).min(6)).unwrap_or(0)
}

/// `value` with exactly `decimals` decimals in the written form of `language`, so that the
/// numbers of a column can be read under each other; `None` if it is not finite. What
/// [`number`] writes with a power of ten is written so here too.
pub fn fixed(value: f64, decimals: usize, language: Language) -> Option<String> {
    let size = value.abs();
    if size == 0.0 {
        return Some(localize(&format!("{size:.decimals$}"), false, language));
    }
    if !(SMALL..LARGE).contains(&size) {
        return number(value, language);
    }
    let plain = format!("{value:.decimals$}");
    Some(localize(&plain, size >= GROUPED_FROM, language))
}

/// How a number is shortened to the digits it is written with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cut {
    /// To the nearest one.
    Nearest,
    /// Never to a larger one: for "at least".
    Down,
    /// Never to a smaller one: for "at most".
    Up,
}

/// Two sizes for one sentence, the larger one first, each shortened as its [`Cut`] says: to
/// three digits of the larger and at least two of the smaller, and to more where they would
/// read alike. `None` where even three more do not show which one is larger: then no sentence
/// says it.
pub fn set_apart(
    larger: (f64, Cut),
    smaller: (f64, Cut),
    language: Language,
) -> Option<(String, String)> {
    let first = 2 - power(larger.0);
    // Digits before the separator are never dropped, but where a power of ten holds them.
    let first = if larger.0 < LARGE {
        first.max(0)
    } else {
        first
    };
    let written = |value: f64, decimals: i32| {
        if (PLAIN_FROM..LARGE).contains(&value) {
            let decimals = usize::try_from(decimals).unwrap_or(0);
            let plain = format!("{value:.decimals$}");
            Some(localize(&plain, value >= GROUPED_FROM, language))
        } else {
            number(value, language)
        }
    };
    (first..first + 4).find_map(|decimals| {
        let own = decimals.max(1 - power(smaller.0));
        let high = shortened(larger.0, decimals, larger.1);
        let low = shortened(smaller.0, own, smaller.1);
        if high > low {
            written(high, decimals).zip(written(low, own))
        } else {
            None
        }
    })
}

/// `value` with `decimals` decimals, or below 0 with so many zeros before the separator, as
/// `cut` says. What the arithmetic leaves behind the last digit is not there: 1.1 - 0.9 is a
/// hair more than 0.2.
fn shortened(value: f64, decimals: i32, cut: Cut) -> f64 {
    const HAIR: f64 = 1e-6;
    let unit = 10_f64.powi(decimals);
    let places = value * unit;
    let whole = match cut {
        Cut::Nearest => places.round(),
        Cut::Down => (places + HAIR).floor(),
        Cut::Up => (places - HAIR).ceil(),
    };
    whole / unit
}

/// The power of ten of the first digit of `value`: 0 for 2.3, -2 for 0.0123. It is read from
/// the written number, since a logarithm can miss a whole power of ten by a hair.
fn power(value: f64) -> i32 {
    let written = format!("{value:e}");
    let exponent = written.split_once('e').map(|(_, exponent)| exponent);
    exponent
        .and_then(|exponent| exponent.parse().ok())
        .unwrap_or(0)
}

/// `text` without zeros at the end of its decimals, and without a point left alone.
fn trim_zeros(text: &str) -> &str {
    if !text.contains('.') {
        return text;
    }
    text.trim_end_matches('0').trim_end_matches('.')
}

/// `plain`, a number written with a point, in the form of `language`, with its whole part
/// in groups of three if `grouped`.
fn localize(plain: &str, grouped: bool, language: Language) -> String {
    let (decimal, group) = match language {
        Language::En => (".", ","),
        Language::De => (",", "."),
    };
    let (sign, rest) = match plain.strip_prefix('-') {
        Some(rest) => ("-", rest),
        None => ("", plain),
    };
    let (whole_part, fraction) = match rest.split_once('.') {
        Some((whole_part, fraction)) => (whole_part, Some(fraction)),
        None => (rest, None),
    };
    let whole_part = if grouped && !whole_part.contains('e') {
        let digits: Vec<char> = whole_part.chars().collect();
        let mut out = String::new();
        for (index, digit) in digits.iter().enumerate() {
            if index > 0 && (digits.len() - index).is_multiple_of(3) {
                out.push_str(group);
            }
            out.push(*digit);
        }
        out
    } else {
        whole_part.to_owned()
    };
    match fraction {
        Some(fraction) => format!("{sign}{whole_part}{decimal}{fraction}"),
        None => format!("{sign}{whole_part}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn en(value: f64) -> String {
        number(value, Language::En).unwrap()
    }

    fn de(value: f64) -> String {
        number(value, Language::De).unwrap()
    }

    #[test]
    fn about_four_digits_are_shown() {
        assert_eq!(en(2.345_678), "2.346");
        assert_eq!(en(0.012_346), "0.01235");
        assert_eq!(en(123.456), "123.5");
        assert_eq!(en(2.5), "2.5");
        assert_eq!(en(3.0), "3");
        assert_eq!(en(-0.25), "-0.25");
    }

    #[test]
    fn the_full_number_keeps_every_digit() {
        let en = |value: f64| full(value, Language::En).unwrap();
        assert_eq!(en(2.345_678_901_2), "2.3456789012");
        assert_eq!(en(12_345.678_9), "12345.6789");
        assert_eq!(en(1.234_567e-9), "1.234567e-9");
        assert_eq!(en(0.0), "0");
        assert_eq!(full(2.345_678, Language::De).unwrap(), "2,345678");
        assert_eq!(full(f64::NAN, Language::En), None);
    }

    #[test]
    fn german_numbers_use_a_comma_and_points_for_groups() {
        assert_eq!(de(2.345_678), "2,346");
        assert_eq!(de(12_345.0), "12.345");
        assert_eq!(en(12_345.0), "12,345");
        assert_eq!(whole(1_234_567, Language::De), "1.234.567");
        assert_eq!(whole(1_240, Language::En), "1240");
    }

    #[test]
    fn small_values_are_never_rounded_to_zero() {
        assert_eq!(en(1.234e-9), "1.23e-9");
        assert_eq!(de(1.0e-5), "1e-5");
        assert_eq!(en(-4.5e-12), "-4.5e-12");
        assert_eq!(en(f64::MIN_POSITIVE), "2.23e-308");
        assert_eq!(en(0.0), "0");
    }

    #[test]
    fn large_values_get_a_power_of_ten() {
        assert_eq!(en(3.0e12), "3e12");
        assert_eq!(de(1.5e9), "1,5e9");
    }

    #[test]
    fn values_that_are_not_finite_have_no_number() {
        assert_eq!(number(f64::NAN, Language::En), None);
        assert_eq!(number(f64::INFINITY, Language::De), None);
        assert_eq!(NonFinite::of(f64::NAN), Some(NonFinite::NotANumber));
        assert_eq!(
            NonFinite::of(f64::NEG_INFINITY),
            Some(NonFinite::MinusInfinity)
        );
        assert_eq!(NonFinite::of(1.0), None);
    }

    #[test]
    fn differences_carry_their_sign_and_shares_are_percent() {
        assert_eq!(signed(0.25, Language::En).unwrap(), "+0.25");
        assert_eq!(signed(-0.25, Language::De).unwrap(), "-0,25");
        assert_eq!(percent(0.95, Language::En), "95%");
        assert_eq!(percent(0.983_333, Language::De), "98,33\u{a0}%");
    }

    /// The numbers of one column, as the window writes them.
    fn column(values: &[f64]) -> Vec<String> {
        let decimals = decimals_of(values.iter().copied());
        let written = values
            .iter()
            .map(|value| fixed(*value, decimals, Language::De));
        written.map(Option::unwrap).collect()
    }

    #[test]
    fn the_numbers_of_a_column_have_the_same_number_of_decimals() {
        assert_eq!(column(&[0.483, 0.630_12]), ["0,4830", "0,6301"]);
        assert_eq!(column(&[5.724, 0.351_6]), ["5,7240", "0,3516"]);
        assert_eq!(column(&[1.339, 1.105]), ["1,339", "1,105"]);
        assert_eq!(column(&[123.4, 99.51]), ["123,40", "99,51"]);
        assert_eq!(column(&[0.001_23, 0.001_56]), ["0,001230", "0,001560"]);
        assert_eq!(column(&[12_345.6, 23_456.7]), ["12.346", "23.457"]);
    }

    /// A value far from the others keeps the form it has everywhere, instead of turning into a
    /// row of zeros or of digits; it does not change how the others are written.
    #[test]
    fn a_column_never_shows_a_small_value_as_zero() {
        assert_eq!(column(&[0.483, 1.2e-7]), ["0,4830", "1,2e-7"]);
        assert_eq!(column(&[2.5e9, 0.483]), ["2,5e9", "0,4830"]);
        assert_eq!(column(&[0.0, 0.483]), ["0,0000", "0,4830"]);
        assert_eq!(column(&[-0.0, 0.483]), ["0,0000", "0,4830"]);
        assert_eq!(column(&[0.0]), ["0"]);
        assert_eq!(fixed(f64::NAN, 4, Language::En), None);
        assert_eq!(fixed(f64::INFINITY, 4, Language::En), None);
        assert_eq!(decimals_of([f64::NAN, f64::INFINITY]), 0);
    }

    /// Two means that lie close together need more decimals to be told apart.
    #[test]
    fn a_small_difference_asks_for_decimals_of_its_own() {
        assert_eq!(decimals_showing(0.147), 2);
        assert_eq!(decimals_showing(0.000_5), 5);
        assert_eq!(decimals_showing(12.0), 0);
        assert_eq!(decimals_showing(1e-12), 6);
        assert_eq!(decimals_showing(f64::NAN), 1);
    }

    /// `larger` as it is and `smaller` as an upper bound, in one sentence.
    fn apart(larger: f64, smaller: f64) -> Option<(String, String)> {
        set_apart((larger, Cut::Nearest), (smaller, Cut::Up), Language::De)
    }

    fn pair(larger: &str, smaller: &str) -> Option<(String, String)> {
        Some((larger.to_owned(), smaller.to_owned()))
    }

    #[test]
    fn two_sizes_in_one_sentence_show_which_of_them_is_larger() {
        assert_eq!(apart(0.147_3, 0.045_8), pair("0,147", "0,046"));
        // With three digits both would read 0,147.
        assert_eq!(apart(0.147_4, 0.146_5), pair("0,1474", "0,1465"));
        assert_eq!(apart(3.254, 0.000_12), pair("3,25", "0,00012"));
        assert_eq!(apart(12_345.6, 78.9), pair("12.346", "79"));
        assert_eq!(
            apart(0.000_412_3, 0.000_214_8),
            pair("0,000412", "0,000215")
        );
        assert_eq!(apart(4.123e-7, 2.148e-7), pair("4,12e-7", "2,15e-7"));
        assert_eq!(apart(4.123e9, 2.148e9), pair("4,12e9", "2,15e9"));
        assert_eq!(apart(0.5, 0.0), pair("0,500", "0"));
    }

    /// "At most" is never said with less than there is, and "at least" never with more. What the
    /// arithmetic leaves behind the last digit is not there.
    #[test]
    fn a_bound_is_rounded_to_the_side_it_holds_on() {
        assert_eq!(apart(1.0, 0.046_01), pair("1,00", "0,047"));
        assert_eq!(apart(1.0, 1.1 - 0.9), pair("1,00", "0,20"));
        let least = |gap: f64| {
            let said = set_apart((gap, Cut::Down), (0.01, Cut::Up), Language::En);
            said.map(|(gap, _)| gap)
        };
        assert_eq!(least(0.147_9).as_deref(), Some("0.147"));
        assert_eq!(least(1.2 - 1.0).as_deref(), Some("0.200"));
    }

    /// What does not show in the digits is not claimed.
    #[test]
    fn sizes_that_look_alike_are_not_set_apart() {
        for (larger, smaller) in [
            (1.0, 1.0),
            (1.0, 2.0),
            (1.000_000_1, 1.0),
            (f64::NAN, 1.0),
            (1.0, f64::NAN),
            (f64::INFINITY, 1.0),
            (1.0, f64::INFINITY),
            (f64::MIN_POSITIVE, f64::MIN_POSITIVE),
            (0.0, 0.0),
        ] {
            assert_eq!(apart(larger, smaller), None, "{larger} and {smaller}");
        }
    }
}
