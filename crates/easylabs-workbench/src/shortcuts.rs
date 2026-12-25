//! The keys in use: the standard keys of the actions with the user's changes, which action a
//! key press means, and what clashes.
//!
//! The settings keep only what the user changed ([`ShortcutSettings`]); the standard keys
//! come from the [`ActionRegistry`]. Changing a key goes through
//! [`ActionRegistry::rebind`], which refuses a key another action uses where both apply,
//! and the keys that move the focus between controls.

use crate::{
    ActionId, ActionRegistry, Area, Arg, KeyChord, Msg, ShortcutScope, ShortcutSettings, WbError,
};
use easylabs_i18n::Translator;

/// Whether `chord` is kept free: Tab and Shift+Tab move the focus from control to control,
/// and taking them would trap a person who works without a mouse.
pub fn is_reserved(chord: &KeyChord) -> bool {
    chord.key() == "Tab" && !chord.ctrl() && !chord.alt()
}

/// Whether `chord` is kept free for actions of `scope`: Tab everywhere ([`is_reserved`]),
/// and outside the canvas also Enter, Space and Escape without Ctrl or Alt. They work the
/// button, field or dialog in focus; an action of the whole window or of an area that took
/// them would stop a dialog from closing and a button from being pressed. The canvas has its
/// own meaning for them (open, choose, leave) and keeps it.
pub fn is_reserved_in(chord: &KeyChord, scope: ShortcutScope) -> bool {
    let works_the_focus = matches!(chord.key(), "Enter" | "Space" | "Escape")
        && !chord.ctrl()
        && !chord.alt()
        && scope != ShortcutScope::Canvas;
    is_reserved(chord) || works_the_focus
}

/// Two actions with the same key where both apply.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActionConflict {
    /// The key.
    pub chord: KeyChord,
    /// The action that comes first in the list of actions.
    pub first: ActionId,
    /// The other action.
    pub second: ActionId,
}

impl ActionConflict {
    /// A sentence that names the key and both actions, in the language of `texts` (from
    /// [`action_texts`](crate::action_texts)); render it with the same texts.
    pub fn message(&self, texts: &Translator<'_>) -> Msg {
        Msg::new("shortcut.conflict")
            .with("key", Arg::Code(shortcut_label(&self.chord, texts)))
            .with("first", Arg::Text(self.first.title().render(texts)))
            .with("second", Arg::Text(self.second.title().render(texts)))
    }
}

/// The keys of one action as they are in use.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Entry {
    id: ActionId,
    scope: ShortcutScope,
    chords: Vec<KeyChord>,
}

/// The keys in use: the standard keys with the user's changes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Keymap {
    entries: Vec<Entry>,
    ignored: Vec<(ActionId, KeyChord)>,
}

impl ActionRegistry {
    /// The keys in use with the changes in `settings`. A key given twice to one action is
    /// kept once; a key kept free for the scope of its action ([`is_reserved_in`]) that
    /// stands in the file is not used and is listed in [`Keymap::ignored`]. Clashes written
    /// into the file are kept and listed in [`Keymap::conflicts`].
    pub fn keymap(&self, settings: &ShortcutSettings) -> Keymap {
        let mut ignored = Vec::new();
        let entries = settings
            .apply(&self.bindings())
            .into_iter()
            .zip(self.specs())
            .map(|(binding, spec)| {
                let mut chords: Vec<KeyChord> = Vec::new();
                for chord in binding.chords {
                    if is_reserved_in(&chord, spec.scope) {
                        ignored.push((spec.id, chord));
                    } else if !chords.contains(&chord) {
                        chords.push(chord);
                    }
                }
                Entry {
                    id: spec.id,
                    scope: spec.scope,
                    chords,
                }
            })
            .collect();
        Keymap { entries, ignored }
    }

    /// The action the standard key `chord` means at `at`; see [`Keymap::by_shortcut`].
    pub fn by_shortcut(&self, chord: &KeyChord, at: ShortcutScope) -> Option<ActionId> {
        self.keymap(&ShortcutSettings::default())
            .by_shortcut(chord, at)
    }

    /// Gives `id` the keys `chords` in `settings`; an empty list leaves it without a key, and
    /// its standard keys remove the change. A key given twice is kept once.
    ///
    /// Refused, with nothing changed: a key kept free (`EL-WB-055`), and a key another
    /// action uses where both apply (`EL-WB-028`, naming that action).
    pub fn rebind(
        &self,
        settings: &mut ShortcutSettings,
        id: ActionId,
        chords: Vec<KeyChord>,
    ) -> Result<(), WbError> {
        let scope = self
            .get(id)
            .map_or(ShortcutScope::Global, |spec| spec.scope);
        if let Some(chord) = chords.iter().find(|chord| is_reserved_in(chord, scope)) {
            return Err(WbError::ShortcutReserved {
                chord: chord.to_string(),
            });
        }
        let mut unique: Vec<KeyChord> = Vec::new();
        for chord in chords {
            if !unique.contains(&chord) {
                unique.push(chord);
            }
        }
        settings.bind(&self.bindings(), id.name(), unique)
    }
}

/// How specific a scope is: a key of the canvas wins over a key of its area, which wins
/// over a key of the whole window.
fn specificity(scope: ShortcutScope) -> u8 {
    match scope {
        ShortcutScope::Global => 0,
        ShortcutScope::Area(_) => 1,
        ShortcutScope::Canvas => 2,
    }
}

/// Whether a key of `scope` applies at `at`.
fn applies(scope: ShortcutScope, at: ShortcutScope) -> bool {
    match scope {
        ShortcutScope::Global => true,
        ShortcutScope::Area(area) => {
            at == ShortcutScope::Area(area) || (at == ShortcutScope::Canvas && area == Area::Design)
        }
        ShortcutScope::Canvas => at == ShortcutScope::Canvas,
    }
}

impl Keymap {
    /// The action the key `chord` means at `at`, which is where the key was pressed:
    /// [`ShortcutScope::Canvas`] while the canvas has the focus (it lies in the area
    /// Design), [`ShortcutScope::Area`] with the area shown otherwise, and
    /// [`ShortcutScope::Global`] while a dialog is on top, so that only keys of the whole
    /// window apply.
    ///
    /// Should two actions share the key there (only possible through a changed settings
    /// file), the one of the narrower scope wins, then the one listed first.
    pub fn by_shortcut(&self, chord: &KeyChord, at: ShortcutScope) -> Option<ActionId> {
        let mut best: Option<&Entry> = None;
        for entry in &self.entries {
            if !applies(entry.scope, at) || !entry.chords.contains(chord) {
                continue;
            }
            if best.is_none_or(|found| specificity(entry.scope) > specificity(found.scope)) {
                best = Some(entry);
            }
        }
        best.map(|entry| entry.id)
    }

    /// The keys of `id`; empty if it has none.
    pub fn shortcuts(&self, id: ActionId) -> &[KeyChord] {
        self.entries
            .iter()
            .find(|entry| entry.id == id)
            .map_or(&[], |entry| entry.chords.as_slice())
    }

    /// Every pair of actions that share a key where both apply, in the order of the list.
    pub fn conflicts(&self) -> Vec<ActionConflict> {
        let mut conflicts = Vec::new();
        for (index, first) in self.entries.iter().enumerate() {
            for second in &self.entries[index + 1..] {
                if !first.scope.overlaps(second.scope) {
                    continue;
                }
                for chord in first
                    .chords
                    .iter()
                    .filter(|chord| second.chords.contains(chord))
                {
                    conflicts.push(ActionConflict {
                        chord: chord.clone(),
                        first: first.id,
                        second: second.id,
                    });
                }
            }
        }
        conflicts
    }

    /// The keys from the settings that are not used because they are kept free.
    pub fn ignored(&self) -> &[(ActionId, KeyChord)] {
        &self.ignored
    }
}

/// `chord` as people read it in the language of `texts` (from
/// [`action_texts`](crate::action_texts)): `Strg+Umschalt+Z`, `Ctrl+Shift+Z`, `Alt+←`.
/// Letters, digits and function keys stay as they are.
pub fn shortcut_label(chord: &KeyChord, texts: &Translator<'_>) -> String {
    let mut parts = Vec::new();
    for (held, key) in [
        (chord.ctrl(), "key_label.ctrl"),
        (chord.shift(), "key_label.shift"),
        (chord.alt(), "key_label.alt"),
    ] {
        if held {
            parts.push(texts.text(key));
        }
    }
    let key = chord.key();
    let plain = key.chars().count() == 1
        || (key.starts_with('F') && key.len() > 1 && key[1..].bytes().all(|b| b.is_ascii_digit()));
    if plain {
        parts.push(key.to_owned());
    } else {
        parts.push(texts.text(&format!("key_label.{}", key.to_ascii_lowercase())));
    }
    parts.join("+")
}
