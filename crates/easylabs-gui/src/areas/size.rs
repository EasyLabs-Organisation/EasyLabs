//! The size of files and of memory in words, and counts as people of each language write them,
//! the same in every area.

use easylabs_i18n::Language;
use easylabs_workbench::format_float;

/// The units of a size, each [`STEP`] times the one before.
const UNITS: [&str; 6] = ["B", "KB", "MB", "GB", "TB", "PB"];

/// How many of one unit make the next one. Memory is sold in these steps, and Windows counts
/// files and disks in them: a computer sold with 16 GB has 16.0 GB here as well.
const STEP: f64 = 1024.0;

/// A size in bytes, short: `33 B`, `412 MB`, `1.14 GB` (`1,14 GB` in German). The exact number
/// is shown next to it where it matters.
pub(crate) fn size(bytes: u64, language: Language) -> String {
    let mut unit = 0;
    let mut scaled = bytes as f64;
    while scaled >= STEP && unit + 1 < UNITS.len() {
        scaled /= STEP;
        unit += 1;
    }
    let digits = |unit: usize, value: f64| -> u8 {
        if unit == 0 || value >= 100.0 {
            0
        } else if value >= 10.0 {
            1
        } else {
            // Below ten one more digit, so that 1.05 GB and 1.14 GB do not look the same.
            2
        }
    };
    // The number as it is shown: 1023.7 MB shows as 1.0 GB, not as 1024 MB, and 9.996 MB as
    // 10.0 MB.
    let rounded = |value: f64, decimals: u8| {
        let factor = 10_f64.powi(i32::from(decimals));
        (value * factor).round() / factor
    };
    let mut decimals = digits(unit, scaled);
    if rounded(scaled, decimals) >= STEP && unit + 1 < UNITS.len() {
        scaled /= STEP;
        unit += 1;
        decimals = digits(unit, scaled);
    }
    decimals = digits(unit, rounded(scaled, decimals));
    let mut number = format_float(scaled, decimals, language);
    if decimals == 2 && number.ends_with('0') {
        // `2.0` says as much as `2.00`.
        number.pop();
    }
    format!("{number} {}", UNITS[unit])
}

/// `value` with its digits in groups of three: `1,234,567` in English, `1.234.567` in German.
pub(crate) fn grouped(value: u64, language: Language) -> String {
    let separator = match language {
        Language::En => ',',
        Language::De => '.',
    };
    let digits = value.to_string();
    let mut shown = String::with_capacity(digits.len() + digits.len() / 3);
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            shown.push(separator);
        }
        shown.push(digit);
    }
    shown
}

/// From here on a count is short in millions: below, two decimals would say too little.
const MILLIONS_FROM: u64 = 100_000;

/// `value` in millions, short: `0.21` for 209,920 and `12.3` for 12,345,678. `None` for a count
/// that is said in full, because it has few digits.
pub(crate) fn in_millions(value: u64, language: Language) -> Option<String> {
    if value < MILLIONS_FROM {
        return None;
    }
    let millions = value as f64 / 1e6;
    // The bounds are those of the number as it is shown: 9.996 is 10.0.
    Some(if millions >= 99.95 {
        grouped(millions.round() as u64, language)
    } else if millions >= 9.995 {
        format_float(millions, 1, language)
    } else {
        format_float(millions, 2, language)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const KB: u64 = 1024;
    const MB: u64 = 1024 * KB;
    const GB: u64 = 1024 * MB;

    #[test]
    fn a_computer_sold_with_16_gb_has_16_gb() {
        assert_eq!(size(16 * GB, Language::En), "16.0 GB");
        assert_eq!(size(24 * GB, Language::De), "24,0 GB");
        assert_eq!(size(100 * GB, Language::En), "100 GB");
    }

    #[test]
    fn sizes_are_short_and_use_the_decimal_sign_of_the_language() {
        assert_eq!(size(0, Language::En), "0 B");
        assert_eq!(size(33, Language::En), "33 B");
        assert_eq!(size(2 * KB, Language::En), "2.0 KB");
        assert_eq!(size(300_000, Language::En), "293 KB");
        assert_eq!(size(412 * MB, Language::En), "412 MB");
        assert_eq!(size(1_170 * MB, Language::En), "1.14 GB");
        assert_eq!(size(1_170 * MB, Language::De), "1,14 GB");
        assert_eq!(size(25_088, Language::De), "24,5 KB");
        assert_eq!(size(3 * 1024 * GB, Language::En), "3.0 TB");
    }

    #[test]
    fn a_size_that_rounds_up_to_the_next_unit_takes_it() {
        assert_eq!(size(GB - 1, Language::En), "1.0 GB");
        assert_eq!(size(GB - 1, Language::De), "1,0 GB");
        assert_eq!(size(MB - 1, Language::En), "1.0 MB");
        assert_eq!(size(KB - 1, Language::En), "1023 B");
        // Rounding also changes how many digits follow the sign.
        assert_eq!(size(10 * MB - 1, Language::En), "10.0 MB");
        assert_eq!(size(100 * MB - 1, Language::En), "100 MB");
    }

    #[test]
    fn digits_are_grouped_as_each_language_writes_them() {
        assert_eq!(grouped(7, Language::En), "7");
        assert_eq!(grouped(1_234, Language::En), "1,234");
        assert_eq!(grouped(16_512, Language::De), "16.512");
        assert_eq!(grouped(1_234_567, Language::De), "1.234.567");
        assert_eq!(grouped(100_000, Language::De), "100.000");
    }

    #[test]
    fn a_large_count_is_said_in_millions_and_a_small_one_in_full() {
        assert_eq!(in_millions(99_999, Language::En), None);
        for (value, english, german) in [
            (100_000, "0.10", "0,10"),
            (209_920, "0.21", "0,21"),
            (1_500_000, "1.50", "1,50"),
            (9_996_000, "10.0", "10,0"),
            (12_345_678, "12.3", "12,3"),
            (99_960_000, "100", "100"),
            (1_240_000_000, "1,240", "1.240"),
        ] {
            assert_eq!(in_millions(value, Language::En).as_deref(), Some(english));
            assert_eq!(in_millions(value, Language::De).as_deref(), Some(german));
        }
    }
}
