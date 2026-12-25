//! The texts of the canvas in the language of the interface.
//!
//! The graph model hands every text over as a [`Msg`]: a key and its values. The keys and
//! their texts live in the locale files of the model (`graph.*`) and of this crate
//! (`graph_view.*`), flat TOML tables in the plural scheme of `easylabs-i18n` (`.one`,
//! `.other`). `easylabs-i18n` cannot read flat keys yet, so [`CanvasTexts`] reads them
//! itself until the texts move there.

use crate::ViewError;
use easylabs_graph_model::{Arg, Description, LOCALE_DE as MODEL_DE, LOCALE_EN as MODEL_EN, Msg};
use easylabs_ir::Language;
use std::collections::HashMap;

/// The English texts of this crate: a TOML table of keys and texts.
pub const LOCALE_EN: &str = include_str!("../locales/en.toml");

/// The German texts of this crate, with the same keys and placeholders as [`LOCALE_EN`].
pub const LOCALE_DE: &str = include_str!("../locales/de.toml");

/// The English texts of the view in space ([`SpaceView`](crate::SpaceView)), in the same
/// form as [`LOCALE_EN`].
pub const SPACE_LOCALE_EN: &str = include_str!("../locales/space.en.toml");

/// The German texts of the view in space, with the same keys and placeholders as
/// [`SPACE_LOCALE_EN`].
pub const SPACE_LOCALE_DE: &str = include_str!("../locales/space.de.toml");

/// The texts of the canvas in one language: those of the graph model, those of this
/// crate, and any further source the caller adds (for example the texts of problems).
#[derive(Debug, Clone, PartialEq)]
pub struct CanvasTexts {
    language: Language,
    texts: HashMap<String, String>,
}

impl CanvasTexts {
    /// The built-in texts of the model and of the canvas in `language`; they name the keys as the
    /// computer they are read on does.
    pub fn builtin(language: Language) -> Result<Self, ViewError> {
        let (model, own, space) = match language {
            Language::En => (MODEL_EN, LOCALE_EN, SPACE_LOCALE_EN),
            Language::De => (MODEL_DE, LOCALE_DE, SPACE_LOCALE_DE),
        };
        let mut texts = Self {
            language,
            texts: HashMap::new(),
        }
        .with_source(model)?
        .with_source(own)?
        .with_source(space)?;
        if cfg!(target_os = "macos") {
            for text in texts.texts.values_mut() {
                *text = with_mac_keys(text);
            }
        }
        Ok(texts)
    }

    /// These texts with the entries of `source`, a flat TOML table of keys and texts. An
    /// entry replaces one with the same key.
    pub fn with_source(mut self, source: &str) -> Result<Self, ViewError> {
        let table: toml::Table = toml::from_str(source).map_err(|error| ViewError::TextSource {
            reason: error.message().to_owned(),
        })?;
        for (key, value) in table {
            let toml::Value::String(text) = value else {
                return Err(ViewError::NotText { key });
            };
            self.texts.insert(key, text);
        }
        Ok(self)
    }

    /// The language of the texts.
    pub fn language(&self) -> Language {
        self.language
    }

    /// The text of `message` with its values filled in. A count picks the form `<key>.one`
    /// or `<key>.other`; a key without a text shows as `[missing: <key>]`.
    pub fn render(&self, message: &Msg) -> String {
        let key = message.key.as_ref();
        let plural = message.args.iter().find_map(|(_, arg)| match arg {
            Arg::Count(count) => Some(if *count == 1 { "one" } else { "other" }),
            _ => None,
        });
        let template = plural
            .and_then(|form| self.texts.get(&format!("{key}.{form}")))
            .or_else(|| self.texts.get(key));
        let Some(template) = template else {
            return format!("[missing: {key}]");
        };
        self.fill(template, message)
    }

    /// Fills the placeholders of `template` in one pass over the template: a value that
    /// itself looks like a placeholder stays as it is.
    fn fill(&self, template: &str, message: &Msg) -> String {
        let mut text = String::with_capacity(template.len());
        let mut rest = template;
        while let Some(open) = rest.find('{') {
            text.push_str(&rest[..open]);
            let after = &rest[open + 1..];
            let arg = after.find('}').and_then(|close| {
                let name = &after[..close];
                message
                    .args
                    .iter()
                    .find(|(key, _)| key.as_ref() == name)
                    .map(|(_, arg)| (close, arg))
            });
            match arg {
                Some((close, arg)) => {
                    text.push_str(&self.value(arg));
                    rest = &after[close + 1..];
                }
                None => {
                    text.push('{');
                    rest = after;
                }
            }
        }
        text.push_str(rest);
        text
    }

    /// The text of a key without values.
    pub fn text(&self, key: &'static str) -> String {
        self.render(&Msg::new(key))
    }

    /// Parts of a description joined into one text, in the style of the language.
    pub fn join(&self, parts: impl IntoIterator<Item = String>) -> String {
        let separator = self.text("graph_view.join");
        parts
            .into_iter()
            .filter(|part| !part.is_empty())
            .collect::<Vec<_>>()
            .join(&separator)
    }

    /// The name and the joined details of a description.
    pub fn describe(&self, description: &Description) -> (String, String) {
        let name = self.render(&description.name);
        let details = self.join(description.details.iter().map(|part| self.render(part)));
        (name, details)
    }

    /// A value as the language writes it.
    fn value(&self, arg: &Arg) -> String {
        match arg {
            Arg::Text(text) | Arg::Code(text) => text.clone(),
            Arg::Int(value) => value.to_string(),
            Arg::Count(value) => value.to_string(),
            Arg::Float { value, decimals } => {
                let written = format!("{value:.precision$}", precision = usize::from(*decimals));
                match self.language {
                    Language::En => written,
                    Language::De => written.replace('.', ","),
                }
            }
        }
    }
}

/// `text` with its keys named as on a Mac, where the command key does what Ctrl does elsewhere.
fn with_mac_keys(text: &str) -> String {
    /// The longer names come first, so that no part of them is taken alone.
    const NAMES: [(&str, &str); 6] = [
        ("Ctrl+Shift+", "⇧⌘"),
        ("Strg+Umschalt+", "⇧⌘"),
        ("Ctrl+arrow", "⌘ arrow"),
        ("Strg+Pfeil", "⌘ Pfeil"),
        ("Ctrl+", "⌘"),
        ("Strg+", "⌘"),
    ];
    let named = text.to_owned();
    NAMES
        .iter()
        .fold(named, |text, (name, signs)| text.replace(name, signs))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn on_a_mac_every_text_names_the_command_key() {
        for source in [
            LOCALE_EN,
            LOCALE_DE,
            SPACE_LOCALE_EN,
            SPACE_LOCALE_DE,
            MODEL_EN,
            MODEL_DE,
        ] {
            let named = with_mac_keys(source);
            assert!(!named.contains("Ctrl") && !named.contains("Strg"));
        }
        assert_eq!(
            with_mac_keys("Ctrl+E collapses it, Ctrl+Shift+G dissolves it"),
            "⌘E collapses it, ⇧⌘G dissolves it"
        );
        assert_eq!(
            with_mac_keys("Strg+Pfeil verschiebt sie"),
            "⌘ Pfeil verschiebt sie"
        );
    }
}
