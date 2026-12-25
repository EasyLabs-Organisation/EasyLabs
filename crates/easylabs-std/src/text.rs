//! Text for people in both languages of the app.

use easylabs_ir::Language;
use serde::{Deserialize, Serialize};

/// One text in English and in German. Both are required, so no text can be missing in one
/// language only.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Bilingual {
    /// The English text.
    pub en: String,
    /// The German text.
    pub de: String,
}

impl Bilingual {
    /// The text in `language`.
    pub fn get(&self, language: Language) -> &str {
        match language {
            Language::En => &self.en,
            Language::De => &self.de,
        }
    }

    /// Whether either text is empty or only white space.
    pub(crate) fn has_empty_part(&self) -> bool {
        self.en.trim().is_empty() || self.de.trim().is_empty()
    }
}
