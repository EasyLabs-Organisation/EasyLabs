//! Texts in two languages, and the folding that makes search ignore case and umlaut spelling.

use easylabs_ir::Language;

/// A text in English and German. Both are always present: a file that lacks one is refused
/// when it is read, so there is no silent fallback to the other language.
///
/// Texts may use a small part of Markdown: paragraphs separated by an empty line, lists
/// whose lines start with `- ` or `1. `, `**bold**`, `*emphasis*` and `` `code` ``.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Text {
    en: String,
    de: String,
}

impl Text {
    /// A text from its two languages. Used by the reader after it has checked both.
    pub(crate) fn new(en: String, de: String) -> Self {
        Self { en, de }
    }

    /// The text in `language`.
    pub fn get(&self, language: Language) -> &str {
        match language {
            Language::En => &self.en,
            Language::De => &self.de,
        }
    }
}

/// Why a text is not acceptable, or `None`. A line break and a tab are allowed; other
/// control characters, and characters that change the direction of writing, are not,
/// because they could hide or reorder what a reader sees.
pub(crate) fn text_fault(text: &str) -> Option<String> {
    if text.trim().is_empty() {
        return Some("the text is empty".to_owned());
    }
    let hidden = |character: char| {
        (character.is_control() && character != '\n' && character != '\t')
            || matches!(character, '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
    };
    text.chars()
        .find(|character| hidden(*character))
        .map(|character| {
            format!(
                "the text holds the character U+{:04X}",
                u32::from(character)
            )
        })
}

/// `text` in the form search compares: lower case, `ä`, `ö`, `ü` written as `ae`, `oe`,
/// `ue`, `ß` as `ss`, hyphens and underscores as spaces, and runs of spaces as one.
///
/// So "Überanpassung", "ueberanpassung" and "UEBERANPASSUNG" fold to the same text. An
/// umlaut written with a combining diaeresis (U+0308) folds the same way.
pub fn fold(text: &str) -> String {
    let mut folded = String::with_capacity(text.len());
    let mut last_space = true;
    for character in text.chars().flat_map(char::to_lowercase) {
        let piece: &str = match character {
            'ä' => "ae",
            'ö' => "oe",
            'ü' => "ue",
            'ß' => "ss",
            '\u{308}' if folded.ends_with(['a', 'o', 'u']) => "e",
            '-' | '_' => " ",
            other if other.is_whitespace() => " ",
            other => {
                folded.push(other);
                last_space = false;
                continue;
            }
        };
        if piece == " " {
            if !last_space {
                folded.push(' ');
                last_space = true;
            }
        } else {
            folded.push_str(piece);
            last_space = false;
        }
    }
    if folded.ends_with(' ') {
        folded.pop();
    }
    folded
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folding_ignores_case_umlaut_spelling_and_hyphens() {
        assert_eq!(fold("Überanpassung"), "ueberanpassung");
        assert_eq!(fold("UEBERANPASSUNG"), "ueberanpassung");
        assert_eq!(fold("Kontextl\u{61}\u{308}nge"), "kontextlaenge");
        assert_eq!(fold("Straße"), "strasse");
        assert_eq!(fold("  Feed-forward   network "), "feed forward network");
        assert_eq!(fold("std.cross_entropy"), "std.cross entropy");
    }

    #[test]
    fn hidden_characters_are_found_and_line_breaks_are_allowed() {
        assert!(text_fault("One.\n\n\tTwo.").is_none());
        assert!(text_fault(" \n ").is_some());
        assert!(text_fault("a\u{7}b").is_some());
        assert!(text_fault("a\u{202e}b").is_some());
        assert!(text_fault("a\u{2067}b").is_some());
    }

    #[test]
    fn a_text_gives_each_language() {
        let text = Text::new("Loss".to_owned(), "Verlust".to_owned());
        assert_eq!(text.get(Language::En), "Loss");
        assert_eq!(text.get(Language::De), "Verlust");
    }
}
