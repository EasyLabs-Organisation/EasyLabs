//! The languages EasyLabs speaks.

pub use easylabs_ir::Language;

/// Every language with its texts, in the order English, German.
pub const LANGUAGES: [Language; 2] = [Language::En, Language::De];

/// The short name of a language, as written in project files and in messages: `en`, `de`.
pub fn language_tag(language: Language) -> &'static str {
    match language {
        Language::En => "en",
        Language::De => "de",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_tag_is_what_a_project_file_writes() {
        for language in LANGUAGES {
            let written = format!("{language:?}").to_lowercase();
            assert_eq!(language_tag(language), written);
        }
    }

    #[test]
    fn the_list_holds_every_language_once() {
        assert_eq!(LANGUAGES.len(), 2);
        assert_ne!(LANGUAGES[0], LANGUAGES[1]);
    }
}
