//! The time of day in UTC, for names of runs and the manifest.

use std::time::{SystemTime, UNIX_EPOCH};

/// A moment, taken apart into its calendar fields (UTC).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Moment {
    year: i64,
    month: u32,
    day: u32,
    hour: u64,
    minute: u64,
    second: u64,
}

impl Moment {
    /// Now. A clock before 1970 counts as 1970.
    pub(crate) fn now() -> Self {
        let seconds = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |elapsed| elapsed.as_secs());
        Self::from_unix(seconds)
    }

    /// The moment `seconds` after 1970-01-01 00:00:00 UTC.
    pub(crate) fn from_unix(seconds: u64) -> Self {
        let days = i64::try_from(seconds / 86_400).unwrap_or(i64::MAX);
        let (year, month, day) = civil_from_days(days);
        let of_day = seconds % 86_400;
        Self {
            year,
            month,
            day,
            hour: of_day / 3_600,
            minute: of_day % 3_600 / 60,
            second: of_day % 60,
        }
    }

    /// As the manifest records it: `2026-12-19T15:30:12Z`.
    pub(crate) fn iso(&self) -> String {
        format!(
            "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}Z",
            self.year, self.month, self.day, self.hour, self.minute, self.second
        )
    }

    /// As part of the name of a run: `20261219-153012`.
    pub(crate) fn stamp(&self) -> String {
        format!(
            "{:04}{:02}{:02}-{:02}{:02}{:02}",
            self.year, self.month, self.day, self.hour, self.minute, self.second
        )
    }
}

/// The date `days` days after 1970-01-01 in the proleptic Gregorian calendar.
///
/// The arithmetic of "chrono-Compatible Low-Level Date Algorithms" by Howard Hinnant:
/// days are counted from 0000-03-01 in eras of 400 years, so that the leap day is the last
/// day of a year.
fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let shifted = days.saturating_add(719_468);
    let era = shifted.div_euclid(146_097);
    let day_of_era = shifted.rem_euclid(146_097);
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_index = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_index + 2) / 5 + 1;
    let month = if month_index < 10 {
        month_index + 3
    } else {
        month_index - 9
    };
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    (
        year,
        u32::try_from(month).unwrap_or(1),
        u32::try_from(day).unwrap_or(1),
    )
}

#[cfg(test)]
mod tests {
    use super::Moment;

    #[test]
    fn known_moments_are_named_correctly() {
        assert_eq!(Moment::from_unix(0).iso(), "1970-01-01T00:00:00Z");
        assert_eq!(Moment::from_unix(951_782_400).iso(), "2000-02-29T00:00:00Z");
        assert_eq!(Moment::from_unix(951_868_800).iso(), "2000-03-01T00:00:00Z");
        assert_eq!(
            Moment::from_unix(1_766_102_400 + 15 * 3_600 + 30 * 60 + 12).iso(),
            "2025-12-19T15:30:12Z"
        );
        assert_eq!(
            Moment::from_unix(1_766_102_400 + 59).stamp(),
            "20251219-000059"
        );
        assert_eq!(
            Moment::from_unix(4_102_444_799).iso(),
            "2099-12-31T23:59:59Z"
        );
    }
}
