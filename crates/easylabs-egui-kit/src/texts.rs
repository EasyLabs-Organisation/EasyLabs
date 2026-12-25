//! The few texts the kit writes itself, in the language of the interface.
//!
//! Everything else a building block shows comes translated from its caller.

use easylabs_i18n::{Language, Translator};
use egui::{Context, Id};
use std::sync::Arc;

/// The texts the building blocks write themselves.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KitTexts {
    /// The button that stops a task.
    pub cancel: String,
    /// The heading of the technical details of a message, and the name of the field that
    /// holds them.
    pub technical_details: String,
    /// The heading of "why" in a message, inside its technical details.
    pub why: String,
    /// The button that copies a message for a report.
    pub copy_report: String,
    /// What a screen reader hears after it.
    pub copied: String,
}

/// The keys of the texts in the translation files.
const KEYS: [&str; 5] = [
    "action.cancel",
    "error_part.details",
    "error_part.why",
    "error_part.copy_report",
    "error_part.copied",
];

impl KitTexts {
    /// The texts in the language of `translator`. A key the translation lacks shows as the
    /// visible marker of the translation crate.
    pub fn from_translator(translator: &Translator<'_>) -> Self {
        Self::from_lookup(|key| translator.text(key))
    }

    /// Each text taken from `lookup` by its key.
    fn from_lookup(lookup: impl Fn(&str) -> String) -> Self {
        let [cancel, technical_details, why, copy_report, copied] = KEYS.map(lookup);
        Self {
            cancel,
            technical_details,
            why,
            copy_report,
            copied,
        }
    }
}

/// The key of the texts in the data of the context.
fn texts_key() -> Id {
    Id::unique("easylabs_egui_kit.texts")
}

/// Sets the texts of the kit, at the start and when the language changes. Takes effect
/// from the next frame, which it asks for.
pub fn set_texts(ctx: &Context, texts: KitTexts) {
    ctx.data_mut(|data| data.insert_temp(texts_key(), Arc::new(texts)));
    ctx.request_repaint();
}

/// The texts in force. Before [`set_texts`] they are the built-in English texts; should
/// those fail to load, each text is its key, visible on screen.
pub fn texts(ctx: &Context) -> Arc<KitTexts> {
    if let Some(texts) = ctx.data(|data| data.get_temp::<Arc<KitTexts>>(texts_key())) {
        return texts;
    }
    let texts = Arc::new(match Translator::builtin(Language::En) {
        Ok(english) => KitTexts::from_translator(&english),
        Err(_) => KitTexts::from_lookup(str::to_owned),
    });
    ctx.data_mut(|data| data.insert_temp(texts_key(), Arc::clone(&texts)));
    texts
}
