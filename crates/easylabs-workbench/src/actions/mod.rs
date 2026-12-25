//! Every action of the window as data: one list feeds the menus, the keys, the command
//! palette and the command line shown for an action.
//!
//! An action has a title and further words the search finds it by (both in [`action_texts`]),
//! keys and the place where they apply ([`ShortcutScope`]), and, where one exists, the
//! subcommand of the command line that does the same. Whether it can run right now, and why
//! not, says [`ActionRegistry::availability`].

mod availability;
mod id;
mod standard;
mod texts;

pub use availability::{ActionFacts, Availability};
pub use id::{ActionId, Direction};
pub use texts::action_texts;

use crate::{Binding, KeyChord, ShortcutScope, WbError, find_conflicts, is_reserved_in};
use std::collections::BTreeSet;

/// The subcommand of the command line that does what an action does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CliRef {
    /// The name of the subcommand, as the core lists it in [`Core::commands`](crate::Core::commands).
    pub command: &'static str,
}

/// The description of one action.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActionSpec {
    /// Which action.
    pub id: ActionId,
    /// The key of its title in [`action_texts`]: `action_title.<name>`.
    pub title: &'static str,

    /// Its standard keys; may be empty. The user's keys come from
    /// [`ActionRegistry::keymap`].
    pub shortcuts: Vec<KeyChord>,
    /// Where its keys apply.
    pub scope: ShortcutScope,
    /// The subcommand that does the same, if there is one (F10).
    pub cli: Option<CliRef>,
}

/// The list of all actions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActionRegistry {
    specs: Vec<ActionSpec>,
}

impl ActionRegistry {
    /// A list of `specs`. Refused are an action listed twice (`EL-WB-054`), a key kept free
    /// for moving the focus (`EL-WB-055`) and one key for two actions where both apply
    /// (`EL-WB-028`).
    pub fn new(specs: Vec<ActionSpec>) -> Result<Self, WbError> {
        let mut seen = BTreeSet::new();
        for spec in &specs {
            if !seen.insert(spec.id) {
                return Err(WbError::ActionDuplicate {
                    action: spec.id.name().to_owned(),
                });
            }
            if let Some(chord) = spec
                .shortcuts
                .iter()
                .find(|chord| is_reserved_in(chord, spec.scope))
            {
                return Err(WbError::ShortcutReserved {
                    chord: chord.to_string(),
                });
            }
        }
        let registry = Self { specs };
        if let Some(conflict) = find_conflicts(&registry.bindings()).into_iter().next() {
            return Err(WbError::ShortcutTaken {
                chord: conflict.chord.to_string(),
                action: conflict.first,
            });
        }
        Ok(registry)
    }

    /// Every action of EasyLabs with its standard keys, in the order the palette lists them
    /// when nothing is typed.
    pub fn standard() -> Result<Self, WbError> {
        Self::new(standard::standard_specs()?)
    }

    /// The actions, in their order.
    pub fn specs(&self) -> &[ActionSpec] {
        &self.specs
    }

    /// The description of `id`.
    pub fn get(&self, id: ActionId) -> Option<&ActionSpec> {
        self.specs.iter().find(|spec| spec.id == id)
    }

    /// The standard keys of every action, under the names the settings file uses; what
    /// [`ShortcutSettings`](crate::ShortcutSettings) takes as its defaults.
    pub fn bindings(&self) -> Vec<Binding> {
        self.specs
            .iter()
            .map(|spec| Binding::new(spec.id.name(), spec.scope, spec.shortcuts.clone()))
            .collect()
    }
}
