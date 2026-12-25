//! The upright axis of a loss curve, the same in Train and in Compare: what it spans, and the
//! numbers written at it. Its foot always has a number, so that nobody takes a curve that lies on
//! the foot for a loss that reached 0.

use crate::UiTexts;
use easylabs_egui_kit::chart::{decimals_for, round_range, round_ticks};
use easylabs_egui_kit::theme::proportions::CHART_TICKS;
use easylabs_i18n::number::{Digits, format_number};

/// Up to which share of the axis its lowest number may stand above the foot for the foot to go
/// without one of its own.
const BARE_FOOT: f64 = 0.1;

/// How many digits the number at the foot of a logarithmic axis has: it is not a round number.
const FOOT_DIGITS: u8 = 2;

/// What the axis spans for losses from `low` to `high`: the round values around them. A
/// logarithmic axis spans the losses alone, since the next power of ten can be far away.
pub(super) fn span(low: f64, high: f64, log: bool) -> (f64, f64) {
    if log {
        (low, high)
    } else {
        round_range(low, high, CHART_TICKS)
    }
}

/// The numbers at an axis from `low` to `high`, from its foot upwards: on a logarithmic axis over
/// at least a power of ten the powers of ten, else round values of the loss.
pub(super) fn ticks(low: f64, high: f64, log: bool, texts: &UiTexts) -> Vec<(f64, String)> {
    let language = texts.language();
    let write = |value: f64, digits: Digits| (value, format_number(value, digits, language));
    let mut ticks: Vec<(f64, String)> = if log && low > 0.0 && high / low >= 10.0 {
        round_ticks(low.log10(), high.log10(), CHART_TICKS, 1.0)
            .into_iter()
            .map(|power| {
                let value = 10_f64.powf(power);
                write(value, Digits::Decimals(decimals_for(value)))
            })
            .collect()
    } else {
        let values = round_ticks(low, high, CHART_TICKS, 0.0);
        let gap = values
            .windows(2)
            .map(|pair| pair[1] - pair[0])
            .fold(f64::INFINITY, f64::min);
        let digits = Digits::Decimals(decimals_for(gap));
        values
            .into_iter()
            .map(|value| write(value, digits))
            .collect()
    };
    if log && low > 0.0 && high > low {
        let share = |value: f64| (value.log10() - low.log10()) / (high.log10() - low.log10());
        if ticks
            .first()
            .is_none_or(|(value, _)| share(*value) > BARE_FOOT)
        {
            ticks.insert(0, write(low, Digits::Significant(FOOT_DIGITS)));
        }
    }
    ticks
}

#[cfg(test)]
mod tests {
    use super::{span, ticks};
    use crate::UiTexts;
    use easylabs_i18n::Language;

    fn labels(low: f64, high: f64, log: bool) -> Vec<String> {
        let texts = UiTexts::new(Language::En).unwrap();
        ticks(low, high, log, &texts)
            .into_iter()
            .map(|(_, label)| label)
            .collect()
    }

    #[test]
    fn both_ends_of_the_axis_have_a_number() {
        let texts = UiTexts::new(Language::En).unwrap();
        for (lowest, highest) in [(0.3532, 5.75), (0.47, 2.61), (1.0, 2.0), (2.3, 2.31)] {
            let (low, high) = span(lowest, highest, false);
            assert!(low <= lowest && high >= highest, "{low} to {high}");
            let ticks = ticks(low, high, false, &texts);
            let near = |value: f64, end: f64| (value - end).abs() < (high - low) / 1_000.0;
            assert!(ticks.first().is_some_and(|(value, _)| near(*value, low)));
            assert!(ticks.last().is_some_and(|(value, _)| near(*value, high)));
        }
    }

    #[test]
    fn a_loss_that_came_close_to_0_shows_how_far_from_it_the_curve_ends() {
        let (low, high) = span(0.3532, 5.75, false);
        assert_eq!(low, 0.0);
        assert_eq!(labels(low, high, false), ["0", "2", "4", "6"]);
    }

    #[test]
    fn the_foot_of_a_logarithmic_axis_has_a_number_without_being_a_round_one() {
        let (low, high) = span(0.3532, 5.75, true);
        assert_eq!((low, high), (0.3532, 5.75));
        assert_eq!(labels(low, high, true), ["0.35", "1"]);
        // A power of ten right above the foot is the number of the foot.
        assert_eq!(labels(0.099, 12.0, true), ["0.1", "1", "10"]);
    }
}
