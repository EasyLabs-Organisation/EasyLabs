//! A setting that breaks a rule, and the collecting of all of them.

use crate::WbError;
use crate::text_safety::is_hidden_or_control;

/// A setting whose value breaks a rule.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SettingFault {
    /// The place of the setting in the file, for example `appearance.scale_percent`.
    pub field: String,
    /// What is wrong, as the rest of the sentence "the setting … ".
    pub reason: String,
}

impl From<SettingFault> for WbError {
    fn from(fault: SettingFault) -> Self {
        WbError::SettingValue {
            field: fault.field,
            reason: fault.reason,
        }
    }
}

/// Collects the faults of one part of the settings under a common prefix.
pub(crate) struct Faults<'a> {
    prefix: String,
    found: &'a mut Vec<SettingFault>,
}

impl<'a> Faults<'a> {
    pub(crate) fn new(prefix: impl Into<String>, found: &'a mut Vec<SettingFault>) -> Self {
        Self {
            prefix: prefix.into(),
            found,
        }
    }

    /// Records that `field` (below the prefix) is wrong because of `reason`.
    pub(crate) fn add(&mut self, field: &str, reason: impl Into<String>) {
        let field = if self.prefix.is_empty() {
            field.to_owned()
        } else if field.is_empty() {
            self.prefix.clone()
        } else {
            format!("{}.{field}", self.prefix)
        };
        self.found.push(SettingFault {
            field,
            reason: reason.into(),
        });
    }

    /// Records a fault of `field` unless `value` lies in `min..=max`.
    pub(crate) fn range<T>(&mut self, field: &str, value: T, min: T, max: T)
    where
        T: PartialOrd + std::fmt::Display + Copy,
    {
        if value < min || value > max {
            self.add(
                field,
                format!("is {value}; it must lie from {min} to {max}"),
            );
        }
    }

    /// Records a fault of `field` unless `value` is at least `min`.
    pub(crate) fn at_least<T>(&mut self, field: &str, value: T, min: T)
    where
        T: PartialOrd + std::fmt::Display + Copy,
    {
        if value < min {
            self.add(field, format!("is {value}; it must be at least {min}"));
        }
    }

    /// Records a fault of `field` unless `name` is a name a person can read: not blank,
    /// without control characters.
    pub(crate) fn name(&mut self, field: &str, name: &str) {
        if let Some(reason) = name_fault(name) {
            self.add(field, reason);
        }
    }
}

/// Why `name` cannot name something a person sees, if it cannot.
pub(crate) fn name_fault(name: &str) -> Option<&'static str> {
    if name.trim().is_empty() {
        Some("is empty")
    } else if name.chars().any(is_hidden_or_control) {
        Some("holds a hidden or control character")
    } else if name.trim() != name {
        Some("starts or ends with a space")
    } else {
        None
    }
}
