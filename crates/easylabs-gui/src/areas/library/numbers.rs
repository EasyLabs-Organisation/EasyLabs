//! Numbers and sizes as people of each language write them.

pub(crate) use crate::areas::size::{grouped, size};
use easylabs_i18n::Language;

/// A size given in MiB (as memory requirements are), short like [`size`].
pub(crate) fn mebibytes(mib: u64, language: Language) -> String {
    size(mib.saturating_mul(1024 * 1024), language)
}

/// A share of a whole in percent, without decimals.
pub(crate) fn percent(part: u64, whole: u64) -> u64 {
    if whole == 0 {
        return 0;
    }
    let share = u128::from(part) * 100 / u128::from(whole);
    u64::try_from(share).unwrap_or(u64::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn memory_is_shown_as_it_is_sold_and_a_share_without_decimals() {
        assert_eq!(mebibytes(16_384, Language::En), "16.0 GB");
        assert_eq!(percent(15_000, 16_384), 91);
        assert_eq!(percent(1, 0), 0);
    }
}
