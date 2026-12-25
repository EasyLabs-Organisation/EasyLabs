//! The keys of the actions of the area, as the settings bind them.

use crate::UiTexts;
use easylabs_workbench::{ActionId, ActionRegistry, Keymap, ShortcutSettings};

/// The key bindings of the settings, read again only when they change.
#[derive(Default)]
pub(super) struct Keys {
    settings: ShortcutSettings,
    keymap: Option<Keymap>,
}

impl Keys {
    /// Follows changed key bindings.
    pub(super) fn follow(&mut self, settings: &ShortcutSettings) {
        if self.keymap.is_none() || self.settings != *settings {
            self.settings = settings.clone();
            self.keymap = ActionRegistry::standard()
                .ok()
                .map(|registry| registry.keymap(settings));
        }
    }

    /// The first key of `action` as people read it; none if it has no key.
    pub(super) fn of(&self, action: ActionId, texts: &UiTexts) -> Option<String> {
        let chord = self.keymap.as_ref()?.shortcuts(action).first()?;
        Some(texts.key_label(chord))
    }
}
