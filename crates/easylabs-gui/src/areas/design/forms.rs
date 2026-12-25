//! The parameters of a node as a form, and the names of blocks in the language of the
//! window.

use super::look::safe;
use crate::UiTexts;
use easylabs_i18n::{Language, Texts, Translator};
use easylabs_ir::BlockId;
use easylabs_workbench::{BlockInfo, Msg};
use std::collections::BTreeSet;
use std::sync::OnceLock;

/// The English texts of the forms of the workbench, built into the program. They use
/// words of the general texts, so they are read together with those.
const FORMS_EN: &str = include_str!("../../../../easylabs-workbench/locales/forms.en.toml");
/// The German texts of the forms of the workbench.
const FORMS_DE: &str = include_str!("../../../../easylabs-workbench/locales/forms.de.toml");
/// The general texts in English.
const GENERAL_EN: &str = include_str!("../../../../easylabs-i18n/locales/en.toml");
/// The general texts in German.
const GENERAL_DE: &str = include_str!("../../../../easylabs-i18n/locales/de.toml");

/// The texts of the forms in both languages, read once.
fn form_texts() -> Option<&'static Texts> {
    static TEXTS: OnceLock<Option<Texts>> = OnceLock::new();
    TEXTS
        .get_or_init(|| {
            let english = format!("{GENERAL_EN}\n{FORMS_EN}");
            let german = format!("{GENERAL_DE}\n{FORMS_DE}");
            Texts::from_sources(&english, &german).ok()
        })
        .as_ref()
}

/// A message of a form in `language`.
pub fn form_message(message: &Msg, language: Language) -> String {
    match form_texts() {
        Some(texts) => {
            let translator: Translator<'_> = texts.translator(language);
            safe(&message.render(&translator))
        }
        None => message.key().to_owned(),
    }
}

/// The title of a block in `language`: its own texts if the core has them, else the title
/// of its description.
pub fn block_title(block: &BlockInfo, language: Language) -> String {
    let title = block
        .texts
        .as_ref()
        .map(|texts| texts.title.get(language))
        .filter(|title| !title.is_empty())
        .unwrap_or(&block.spec.title);
    safe(title)
}

/// The titles more than one of `blocks` has, as [`block_title`] says them. A variant keeps the
/// title of the block it was made from, so a list names the ids of the two as well.
pub fn shared_titles(blocks: &[BlockInfo], language: Language) -> BTreeSet<String> {
    let mut seen = BTreeSet::new();
    blocks
        .iter()
        .map(|block| block_title(block, language))
        .filter(|title| !seen.insert(title.clone()))
        .collect()
}

/// One line about what a block does, in `language`.
pub fn block_summary(block: &BlockInfo, language: Language) -> String {
    let summary = block
        .texts
        .as_ref()
        .map(|texts| texts.summary.get(language))
        .filter(|summary| !summary.is_empty())
        .unwrap_or(&block.spec.summary);
    safe(summary)
}

/// The parameters of the built-in blocks that are called by a word of their own.
const TITLED: [&str; 15] = [
    "width",
    "vocab",
    "context",
    "heads",
    "kv_heads",
    "hidden",
    "ratio",
    "bias",
    "rope",
    "theta",
    "experts",
    "top_k",
    "renormalize",
    "expert",
    "epsilon",
];

/// What the parameter `name` of `block` is called: a word people know where a built-in block has
/// one of the usual parameters, else its name.
pub fn param_title(block: &BlockId, name: &str, texts: &UiTexts) -> String {
    if block.as_str().starts_with("std.") && TITLED.contains(&name) {
        texts.text(&format!("design.param.{name}"))
    } else {
        safe(name)
    }
}

/// One line about a parameter of a block, in `language`.
pub fn param_summary(block: &BlockInfo, name: &str, fallback: &str, language: Language) -> String {
    let summary = block
        .texts
        .as_ref()
        .and_then(|texts| texts.params.get(name))
        .map(|text| text.get(language))
        .filter(|text| !text.is_empty())
        .unwrap_or(fallback);
    safe(summary)
}
