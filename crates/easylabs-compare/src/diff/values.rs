//! The building blocks of the difference types: a changed setting, a changed id, a changed
//! parameter.

use easylabs_ir::ParamValue;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// A setting that has another value. Values are shown as text so that every kind of setting,
/// including a seed beyond the range of a signed number, is compared exactly.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SettingChange {
    /// The name of the setting.
    pub name: String,
    /// The value before.
    pub old: String,
    /// The value after.
    pub new: String,
}

/// An id or a name that changed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct IdChange {
    /// The id before.
    pub old: String,
    /// The id after.
    pub new: String,
}

/// How the value of one parameter changed. A whole number and a number with a fraction are
/// different values, even if they are equal as numbers.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum ValueChange {
    /// The parameter is new.
    Added {
        /// The value after.
        new: ParamValue,
    },
    /// The parameter is gone.
    Removed {
        /// The value before.
        old: ParamValue,
    },
    /// The parameter has another value.
    Changed {
        /// The value before.
        old: ParamValue,
        /// The value after.
        new: ParamValue,
    },
}

/// One parameter that changed.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ParamChange {
    /// The name of the parameter.
    pub name: String,
    /// What happened to it.
    pub change: ValueChange,
}

/// The parameters that differ, in the order of their names.
pub(crate) fn diff_params(
    old: &BTreeMap<String, ParamValue>,
    new: &BTreeMap<String, ParamValue>,
) -> Vec<ParamChange> {
    let mut names: Vec<&String> = old.keys().chain(new.keys()).collect();
    names.sort_unstable();
    names.dedup();
    names
        .into_iter()
        .filter_map(|name| {
            let change = match (old.get(name), new.get(name)) {
                (Some(old), Some(new)) if old != new => ValueChange::Changed {
                    old: old.clone(),
                    new: new.clone(),
                },
                (Some(old), None) => ValueChange::Removed { old: old.clone() },
                (None, Some(new)) => ValueChange::Added { new: new.clone() },
                _ => return None,
            };
            Some(ParamChange {
                name: name.clone(),
                change,
            })
        })
        .collect()
}

pub(crate) fn setting(name: &str, old: String, new: String) -> Option<SettingChange> {
    (old != new).then(|| SettingChange {
        name: name.to_owned(),
        old,
        new,
    })
}
