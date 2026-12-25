//! The ranges of the sampler settings, as data, so that a form can show them and every
//! check uses the same bounds.

use std::fmt::Write;

/// The values a sampler setting accepts: a number from `minimum` up to `maximum`, each
/// bound included or not, and a whole number if `whole` says so. `None` as the maximum
/// means "any finite number". Values that are not numbers or are infinite are never
/// accepted.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ParamRange {
    /// The name of the setting, as a block parameter calls it.
    pub name: &'static str,
    /// The lower bound.
    pub minimum: f64,
    /// Whether the lower bound itself is accepted.
    pub minimum_included: bool,
    /// The upper bound, if there is one.
    pub maximum: Option<f64>,
    /// Whether the upper bound itself is accepted.
    pub maximum_included: bool,
    /// Whether only whole numbers are accepted.
    pub whole: bool,
}

impl ParamRange {
    /// Temperature: 0 or more. 0 always takes the most likely token.
    pub const TEMPERATURE: Self = Self {
        name: "temperature",
        minimum: 0.0,
        minimum_included: true,
        maximum: None,
        maximum_included: false,
        whole: false,
    };

    /// Top-k: a whole number of 0 or more. 0 switches the filter off.
    ///
    /// The block reads it as a signed 64-bit integer, so the range ends below 2^63, the
    /// first whole number that does not fit. The setting
    /// [`SamplerSettings::top_k`](crate::SamplerSettings::top_k) itself takes any `usize`: a
    /// number at least the size of the vocabulary keeps all.
    pub const TOP_K: Self = Self {
        name: "top_k",
        minimum: 0.0,
        minimum_included: true,
        maximum: Some(9_223_372_036_854_775_808.0),
        maximum_included: false,
        whole: true,
    };

    /// Top-p: above 0, up to and with 1. 1 switches the filter off.
    pub const TOP_P: Self = Self {
        name: "top_p",
        minimum: 0.0,
        minimum_included: false,
        maximum: Some(1.0),
        maximum_included: true,
        whole: false,
    };

    /// Min-p: from 0 up to and with 1. 0 switches the filter off.
    pub const MIN_P: Self = Self {
        name: "min_p",
        minimum: 0.0,
        minimum_included: true,
        maximum: Some(1.0),
        maximum_included: true,
        whole: false,
    };

    /// Repetition penalty: above 0. 1 switches it off; below 1 favours repetition.
    pub const REPETITION_PENALTY: Self = Self {
        name: "penalty",
        minimum: 0.0,
        minimum_included: false,
        maximum: None,
        maximum_included: false,
        whole: false,
    };

    /// Every range, in the order of the filter chain.
    pub const ALL: [Self; 5] = [
        Self::REPETITION_PENALTY,
        Self::TEMPERATURE,
        Self::TOP_K,
        Self::TOP_P,
        Self::MIN_P,
    ];

    /// Whether `value` is in the range.
    pub fn contains(&self, value: f64) -> bool {
        if !value.is_finite() {
            return false;
        }
        let above = if self.minimum_included {
            value >= self.minimum
        } else {
            value > self.minimum
        };
        let below = match self.maximum {
            None => true,
            Some(maximum) if self.maximum_included => value <= maximum,
            Some(maximum) => value < maximum,
        };
        above && below && (!self.whole || value.fract() == 0.0)
    }

    /// The range in words, for example `from 0 (included) up to 1 (included)`, followed by
    /// `, whole numbers only` where only whole numbers are accepted.
    pub fn describe(&self) -> String {
        let mut text = format!(
            "from {} ({})",
            self.minimum,
            if self.minimum_included {
                "included"
            } else {
                "excluded"
            }
        );
        match self.maximum {
            Some(maximum) => {
                let _ = write!(
                    text,
                    " up to {maximum} ({})",
                    if self.maximum_included {
                        "included"
                    } else {
                        "excluded"
                    }
                );
            }
            None => text.push_str(" up to any finite number"),
        }
        if self.whole {
            text.push_str(", whole numbers only");
        }
        text
    }

    /// Checks `value` against the range; the error says what was given and what fits.
    pub(crate) fn check(&self, value: f64) -> Result<(), crate::DecodeError> {
        if self.contains(value) {
            Ok(())
        } else {
            Err(crate::DecodeError::Setting {
                name: self.name,
                reason: format!("is {value}, a number {} is needed", self.describe()),
            })
        }
    }
}
