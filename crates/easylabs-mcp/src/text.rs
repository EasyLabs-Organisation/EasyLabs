//! Characters that deceive a display: text that a person reads in a proposal or a message
//! has to show what it holds.
//!
//! A character is deceptive if it is shown differently from what it is, or not at all:
//!
//! - control characters (`U+0000` to `U+001F`, `U+007F` to `U+009F`);
//! - format characters, which turn text around (`U+202A` to `U+202E`, `U+2066` to
//!   `U+2069`, `U+200E`, `U+200F`, `U+061C`), hide (`U+200B` to `U+200D`, `U+2060` to
//!   `U+2064`, `U+FEFF`, `U+00AD`) or tag text (`U+E0000` to `U+E007F`), and the others of
//!   the Unicode category Cf;
//! - every white space but the plain space, such as `U+00A0` or `U+3000`, and the line
//!   and paragraph separators `U+2028` and `U+2029`;
//! - characters that are drawn as nothing: fillers (`U+115F`, `U+1160`, `U+3164`,
//!   `U+FFA0`, `U+2800`, `U+17B4`, `U+17B5`), the combining grapheme joiner `U+034F` and
//!   the variation selectors;
//! - characters of private use and non-characters, which have no agreed form.
//!
//! Not covered are letters that look alike in different scripts (`a` and the Cyrillic
//! `а`), combining marks that overlay others, and code points that a later version of
//! Unicode assigns: telling those apart needs the tables of the Unicode standard.

/// Whether `character` is deceptive (see the module documentation).
pub(crate) fn is_deceptive(character: char) -> bool {
    if character.is_control() || (character.is_whitespace() && character != ' ') {
        return true;
    }
    let code = u32::from(character);
    let noncharacter = (0xFDD0..=0xFDEF).contains(&code) || code & 0xFFFE == 0xFFFE;
    noncharacter
        || matches!(
            code,
            // Format characters (category Cf).
            0x00AD
                | 0x0600..=0x0605
                | 0x061C
                | 0x06DD
                | 0x070F
                | 0x0890..=0x0891
                | 0x08E2
                | 0x180E
                | 0x200B..=0x200F
                | 0x202A..=0x202E
                | 0x2060..=0x2064
                | 0x2066..=0x206F
                | 0xFEFF
                | 0xFFF9..=0xFFFB
                | 0x110BD
                | 0x110CD
                | 0x13430..=0x1343F
                | 0x1BCA0..=0x1BCA3
                | 0x1D173..=0x1D17A
                | 0xE0001
                | 0xE0020..=0xE007F
                // Drawn as nothing.
                | 0x034F
                | 0x115F
                | 0x1160
                | 0x17B4
                | 0x17B5
                | 0x180B..=0x180D
                | 0x180F
                | 0x2800
                | 0x3164
                | 0xFFA0
                | 0xFE00..=0xFE0F
                | 0xE0100..=0xE01EF
                // Private use.
                | 0xE000..=0xF8FF
                | 0xF_0000..=0xF_FFFD
                | 0x10_0000..=0x10_FFFD
        )
}

/// Whether `text` holds a deceptive character.
pub(crate) fn has_deceptive(text: &str) -> bool {
    text.chars().any(is_deceptive)
}

/// `json`, a JSON text, with every deceptive character written as a JSON escape
/// (`\uXXXX`, as a pair above `U+FFFF`).
///
/// A deceptive character can only stand inside a string of a JSON text, where its escape
/// means the same character; so the result is JSON with the same value, and it shows
/// every character it holds.
pub(crate) fn visible_json(json: &str) -> String {
    let mut shown = String::with_capacity(json.len());
    for character in json.chars() {
        if is_deceptive(character) {
            let mut units = [0u16; 2];
            for unit in character.encode_utf16(&mut units) {
                shown.push_str(&format!("\\u{unit:04x}"));
            }
        } else {
            shown.push(character);
        }
    }
    shown
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn characters_that_turn_hide_or_tag_text_are_deceptive() {
        for character in [
            '\u{0}',
            '\n',
            '\u{7f}',
            '\u{85}',
            '\u{a0}',
            '\u{ad}',
            '\u{34f}',
            '\u{61c}',
            '\u{180e}',
            '\u{200b}',
            '\u{200d}',
            '\u{200e}',
            '\u{2028}',
            '\u{2029}',
            '\u{202e}',
            '\u{2060}',
            '\u{2066}',
            '\u{2069}',
            '\u{3000}',
            '\u{3164}',
            '\u{fe0f}',
            '\u{feff}',
            '\u{fffe}',
            '\u{e000}',
            '\u{e0001}',
            '\u{e0041}',
            '\u{e0100}',
            '\u{10fffd}',
        ] {
            assert!(is_deceptive(character), "{:04x}", u32::from(character));
        }
        for character in ['a', ' ', 'ä', 'ß', 'Ж', '中', 'ا', '€', '😀', '\u{fffd}'] {
            assert!(!is_deceptive(character), "{character}");
        }
    }

    #[test]
    fn the_visible_form_is_the_same_json_and_shows_every_character() {
        let value = json!({"name\u{202e}": ["a\u{200b}b", "x\u{e0041}", "plain ä"]});
        let text = String::from_utf8(easylabs_ir::canonical_bytes(&value)).unwrap_or_default();
        assert!(has_deceptive(&text));
        let shown = visible_json(&text);
        assert!(!has_deceptive(&shown), "{shown}");
        assert!(
            shown.contains("\\u202e") && shown.contains("\\udb40\\udc41"),
            "{shown}"
        );
        let back: serde_json::Value = serde_json::from_str(&shown).unwrap_or_default();
        assert_eq!(back, value);
    }
}
