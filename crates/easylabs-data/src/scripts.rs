//! A rough sorting of characters into writing systems, by Unicode block.

use serde::{Deserialize, Serialize};

/// The writing system of a character, as far as its Unicode block tells.
///
/// The sorting is rough: it knows the main blocks of the most used scripts and puts every
/// character that is not a letter (digits, punctuation, symbols, spaces, marks, emoji) into
/// [`Script::Common`] and every other letter into [`Script::Other`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Script {
    /// Latin letters, with accents and extensions.
    Latin,
    /// Greek.
    Greek,
    /// Cyrillic.
    Cyrillic,
    /// Armenian.
    Armenian,
    /// Hebrew.
    Hebrew,
    /// Arabic.
    Arabic,
    /// Devanagari.
    Devanagari,
    /// Bengali.
    Bengali,
    /// Thai.
    Thai,
    /// Georgian.
    Georgian,
    /// Korean Hangul.
    Hangul,
    /// Japanese Hiragana and Katakana.
    Kana,
    /// Chinese characters, also as used in Japanese and Korean.
    Han,
    /// Characters that are not letters.
    Common,
    /// Letters of any other script.
    Other,
}

impl Script {
    /// The script of `character`.
    pub fn of(character: char) -> Self {
        if !character.is_alphabetic() {
            return Self::Common;
        }
        match u32::from(character) {
            0x41..=0x5A
            | 0x61..=0x7A
            | 0xAA
            | 0xBA
            | 0xC0..=0x24F
            | 0x1E00..=0x1EFF
            | 0x2C60..=0x2C7F
            | 0xA720..=0xA7FF
            | 0xAB30..=0xAB6F
            | 0xFB00..=0xFB06
            | 0xFF21..=0xFF3A
            | 0xFF41..=0xFF5A => Self::Latin,
            0x370..=0x3FF | 0x1F00..=0x1FFF => Self::Greek,
            0x400..=0x52F | 0x1C80..=0x1C8F | 0x2DE0..=0x2DFF | 0xA640..=0xA69F => Self::Cyrillic,
            0x530..=0x58F => Self::Armenian,
            0x590..=0x5FF | 0xFB1D..=0xFB4F => Self::Hebrew,
            0x600..=0x6FF | 0x750..=0x77F | 0x8A0..=0x8FF | 0xFB50..=0xFDFF | 0xFE70..=0xFEFF => {
                Self::Arabic
            }
            0x900..=0x97F => Self::Devanagari,
            0x980..=0x9FF => Self::Bengali,
            0xE00..=0xE7F => Self::Thai,
            0x10A0..=0x10FF | 0x2D00..=0x2D2F => Self::Georgian,
            0x1100..=0x11FF | 0x3130..=0x318F | 0xAC00..=0xD7AF => Self::Hangul,
            0x3040..=0x30FF | 0x31F0..=0x31FF | 0xFF66..=0xFF9F => Self::Kana,
            0x2E80..=0x2FDF
            | 0x3005..=0x3007
            | 0x3400..=0x4DBF
            | 0x4E00..=0x9FFF
            | 0xF900..=0xFAFF
            | 0x20000..=0x3134F => Self::Han,
            _ => Self::Other,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Script;

    #[test]
    fn characters_are_sorted_into_scripts() {
        let cases = [
            ('a', Script::Latin),
            ('ß', Script::Latin),
            ('Ő', Script::Latin),
            ('λ', Script::Greek),
            ('ж', Script::Cyrillic),
            ('ש', Script::Hebrew),
            ('ب', Script::Arabic),
            ('क', Script::Devanagari),
            ('ก', Script::Thai),
            ('한', Script::Hangul),
            ('か', Script::Kana),
            ('カ', Script::Kana),
            ('字', Script::Han),
            ('7', Script::Common),
            (' ', Script::Common),
            ('!', Script::Common),
            ('×', Script::Common),
            ('\u{FEFF}', Script::Common),
            ('😀', Script::Common),
            ('ᚠ', Script::Other),
        ];
        for (character, script) in cases {
            assert_eq!(Script::of(character), script, "{character:?}");
        }
    }
}
