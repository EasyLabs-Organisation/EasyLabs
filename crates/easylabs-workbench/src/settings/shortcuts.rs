//! Key bindings: what the user changed, and the guard against one key with two meanings.
//!
//! The actions and their default keys are not defined here but by the list of actions of
//! the interface; this module takes them as [`Binding`]s. The settings keep only what the
//! user changed.

use super::fault::Faults;
use crate::{Area, WbError};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::{collections::BTreeMap, fmt};

/// The names of the keys a combination can end in, as written in the settings.
pub const KEY_NAMES: &[&str] = &[
    "A",
    "B",
    "C",
    "D",
    "E",
    "F",
    "G",
    "H",
    "I",
    "J",
    "K",
    "L",
    "M",
    "N",
    "O",
    "P",
    "Q",
    "R",
    "S",
    "T",
    "U",
    "V",
    "W",
    "X",
    "Y",
    "Z",
    "0",
    "1",
    "2",
    "3",
    "4",
    "5",
    "6",
    "7",
    "8",
    "9",
    "F1",
    "F2",
    "F3",
    "F4",
    "F5",
    "F6",
    "F7",
    "F8",
    "F9",
    "F10",
    "F11",
    "F12",
    "F13",
    "F14",
    "F15",
    "F16",
    "F17",
    "F18",
    "F19",
    "F20",
    "Enter",
    "Escape",
    "Tab",
    "Space",
    "Backspace",
    "Delete",
    "Insert",
    "Home",
    "End",
    "PageUp",
    "PageDown",
    "ArrowUp",
    "ArrowDown",
    "ArrowLeft",
    "ArrowRight",
    "Plus",
    "Minus",
    "Equals",
    "Comma",
    "Period",
    "Slash",
    "Backslash",
    "Semicolon",
    "Quote",
    "OpenBracket",
    "CloseBracket",
    "Backtick",
];

/// A key with the modifiers held down with it: `Ctrl+Shift+K`.
///
/// Written with the modifiers in the order `Ctrl`, `Shift`, `Alt`, then one name of
/// [`KEY_NAMES`], joined by `+`. Reading ignores case and the order of the modifiers.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct KeyChord {
    key: &'static str,
    ctrl: bool,
    shift: bool,
    alt: bool,
}

impl KeyChord {
    /// The key `key` (a name of [`KEY_NAMES`], any case) with the given modifiers.
    pub fn new(key: &str, ctrl: bool, shift: bool, alt: bool) -> Result<Self, WbError> {
        let key = key_name(key).ok_or_else(|| WbError::ShortcutText {
            text: key.to_owned(),
            reason: "this key has no name EasyLabs knows".to_owned(),
        })?;
        Ok(Self {
            key,
            ctrl,
            shift,
            alt,
        })
    }

    /// Reads `Ctrl+Shift+K`.
    pub fn parse(text: &str) -> Result<Self, WbError> {
        let refused = |reason: &str| WbError::ShortcutText {
            text: text.to_owned(),
            reason: reason.to_owned(),
        };
        let parts: Vec<&str> = text.split('+').collect();
        if parts.iter().any(|part| part.is_empty()) {
            return Err(refused("a part between the \"+\" is empty"));
        }
        let Some((key, modifiers)) = parts.split_last() else {
            return Err(refused("it is empty"));
        };
        let (mut ctrl, mut shift, mut alt) = (false, false, false);
        for modifier in modifiers {
            let held = match modifier.to_ascii_lowercase().as_str() {
                "ctrl" | "control" => &mut ctrl,
                "shift" => &mut shift,
                "alt" => &mut alt,
                _ => return Err(refused("only Ctrl, Shift and Alt can come before the key")),
            };
            if *held {
                return Err(refused("a modifier is given twice"));
            }
            *held = true;
        }
        let key =
            key_name(key).ok_or_else(|| refused("the last part is not a key EasyLabs knows"))?;
        Ok(Self {
            key,
            ctrl,
            shift,
            alt,
        })
    }

    /// The name of the key, as in [`KEY_NAMES`].
    pub fn key(&self) -> &'static str {
        self.key
    }

    /// Whether Ctrl is held.
    pub fn ctrl(&self) -> bool {
        self.ctrl
    }

    /// Whether Shift is held.
    pub fn shift(&self) -> bool {
        self.shift
    }

    /// Whether Alt is held.
    pub fn alt(&self) -> bool {
        self.alt
    }
}

/// The name in [`KEY_NAMES`] that `text` stands for, ignoring case.
fn key_name(text: &str) -> Option<&'static str> {
    KEY_NAMES
        .iter()
        .find(|name| name.eq_ignore_ascii_case(text))
        .copied()
}

impl fmt::Display for KeyChord {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (held, name) in [
            (self.ctrl, "Ctrl+"),
            (self.shift, "Shift+"),
            (self.alt, "Alt+"),
        ] {
            if held {
                formatter.write_str(name)?;
            }
        }
        formatter.write_str(self.key)
    }
}

impl Serialize for KeyChord {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for KeyChord {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        Self::parse(&text).map_err(serde::de::Error::custom)
    }
}

/// Where a key binding applies.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ShortcutScope {
    /// Everywhere.
    Global,
    /// In one area.
    Area(Area),
    /// On the graph canvas, which lies in the area Design.
    Canvas,
}

impl ShortcutScope {
    /// Whether a key could be meant for both scopes at the same moment.
    pub fn overlaps(self, other: ShortcutScope) -> bool {
        match (self, other) {
            (Self::Global, _) | (_, Self::Global) | (Self::Canvas, Self::Canvas) => true,
            (Self::Area(first), Self::Area(second)) => first == second,
            (Self::Canvas, Self::Area(area)) | (Self::Area(area), Self::Canvas) => {
                area == Area::Design
            }
        }
    }
}

/// The keys of one action.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Binding {
    /// The name of the action.
    pub action: String,
    /// Where its keys apply.
    pub scope: ShortcutScope,
    /// Its keys; may be empty.
    pub chords: Vec<KeyChord>,
}

impl Binding {
    /// The binding of `action`.
    pub fn new(action: &str, scope: ShortcutScope, chords: Vec<KeyChord>) -> Self {
        Self {
            action: action.to_owned(),
            scope,
            chords,
        }
    }
}

/// Two actions with the same key where both apply.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShortcutConflict {
    /// The key.
    pub chord: KeyChord,
    /// The action that comes first in the list.
    pub first: String,
    /// The other action.
    pub second: String,
}

/// Every pair of actions in `bindings` that share a key in overlapping scopes.
pub fn find_conflicts(bindings: &[Binding]) -> Vec<ShortcutConflict> {
    let mut conflicts = Vec::new();
    for (index, first) in bindings.iter().enumerate() {
        for second in &bindings[index + 1..] {
            if !first.scope.overlaps(second.scope) {
                continue;
            }
            for chord in first
                .chords
                .iter()
                .filter(|chord| second.chords.contains(chord))
            {
                conflicts.push(ShortcutConflict {
                    chord: chord.clone(),
                    first: first.action.clone(),
                    second: second.action.clone(),
                });
            }
        }
    }
    conflicts
}

/// The key bindings the user changed, by action. An empty list leaves the action without
/// a key.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ShortcutSettings {
    /// The keys of each action the user changed.
    pub bindings: BTreeMap<String, Vec<KeyChord>>,
}

impl ShortcutSettings {
    /// `defaults` with the user's changes. A change for an action `defaults` does not
    /// have is not used (see [`unknown_actions`](Self::unknown_actions)).
    pub fn apply(&self, defaults: &[Binding]) -> Vec<Binding> {
        defaults
            .iter()
            .map(|binding| match self.bindings.get(&binding.action) {
                Some(chords) => Binding {
                    chords: chords.clone(),
                    ..binding.clone()
                },
                None => binding.clone(),
            })
            .collect()
    }

    /// Gives `action` the keys `chords`. Refused when the action is not in `defaults`, or
    /// when a key is in use by another action where both apply; then nothing changes.
    pub fn bind(
        &mut self,
        defaults: &[Binding],
        action: &str,
        chords: Vec<KeyChord>,
    ) -> Result<(), WbError> {
        let Some(default) = defaults.iter().find(|binding| binding.action == action) else {
            return Err(WbError::ShortcutUnknownAction {
                action: action.to_owned(),
            });
        };
        let mut candidate = self.clone();
        if chords == default.chords {
            candidate.bindings.remove(action);
        } else {
            candidate.bindings.insert(action.to_owned(), chords);
        }
        let clash = find_conflicts(&candidate.apply(defaults))
            .into_iter()
            .find(|conflict| conflict.first == action || conflict.second == action);
        if let Some(conflict) = clash {
            let other = if conflict.first == action {
                conflict.second
            } else {
                conflict.first
            };
            return Err(WbError::ShortcutTaken {
                chord: conflict.chord.to_string(),
                action: other,
            });
        }
        *self = candidate;
        Ok(())
    }

    /// Puts back the default keys of `action`; `false` if they were not changed.
    pub fn reset_action(&mut self, action: &str) -> bool {
        self.bindings.remove(action).is_some()
    }

    /// The conflicts of the keys in use, after the user's changes.
    pub fn conflicts(&self, defaults: &[Binding]) -> Vec<ShortcutConflict> {
        find_conflicts(&self.apply(defaults))
    }

    /// The actions the settings change that `defaults` does not know, for example from a
    /// newer version. They are kept in the file and not used.
    pub fn unknown_actions(&self, defaults: &[Binding]) -> Vec<String> {
        self.bindings
            .keys()
            .filter(|action| !defaults.iter().any(|binding| &binding.action == *action))
            .cloned()
            .collect()
    }

    pub(crate) fn faults(&self, faults: &mut Faults<'_>) {
        for (action, chords) in &self.bindings {
            if action.trim().is_empty() {
                faults.add("bindings", "names an action without a name");
            }
            for (index, chord) in chords.iter().enumerate() {
                if chords[..index].contains(chord) {
                    faults.add(
                        &format!("bindings.{action}"),
                        format!("lists {chord} twice"),
                    );
                }
            }
        }
    }
}
