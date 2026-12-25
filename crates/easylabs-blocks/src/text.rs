//! Characters that deceive a display: a title or a summary a person reads, for example
//! before approving a block of a project from elsewhere, has to show what it holds.
//!
//! A character is deceptive if it is shown differently from what it is, or not at all:
//! control characters; format characters, which turn text around (`U+202A` to `U+202E`,
//! `U+2066` to `U+2069`, `U+200E`, `U+200F`, `U+061C`), hide (`U+200B` to `U+200D`,
//! `U+2060` to `U+2064`, `U+FEFF`, `U+00AD`) or tag text (`U+E0000` to `U+E007F`), and the
//! others of the Unicode category Cf; every white space but the plain space; characters
//! drawn as nothing (fillers, the combining grapheme joiner, variation selectors);
//! characters of private use and non-characters. It is the rule `easylabs-mcp` applies to
//! the text of a proposal.
//!
//! Not covered are letters that look alike in different scripts and combining marks that
//! overlay others: telling those apart needs the tables of the Unicode standard. Ids, file
//! and parameter names are plain ASCII, so for them the question does not arise.

/// `text` as a description may hold it: every white space and control character is a plain
/// space, every other deceptive character is left out, nothing stands around it, and it ends
/// after at most `max_bytes` bytes. For a text EasyLabs takes from a source by itself, such as
/// the comment at a parameter: nobody could correct it in the description.
pub(crate) fn shown_text(text: &str, max_bytes: usize) -> String {
    let mut shown = String::with_capacity(text.len().min(max_bytes));
    for character in text.chars() {
        let character = if character.is_control() || character.is_whitespace() {
            ' '
        } else if is_deceptive(character) {
            continue;
        } else {
            character
        };
        if shown.len() + character.len_utf8() > max_bytes {
            break;
        }
        shown.push(character);
    }
    shown.trim().to_owned()
}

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

#[cfg(test)]
mod tests {
    use super::{is_deceptive, shown_text};

    #[test]
    fn what_turns_hides_or_is_not_drawn_deceives() {
        for character in [
            '\u{0}',
            '\u{7}',
            '\n',
            '\t',
            '\u{7f}',
            '\u{85}',
            '\u{a0}',
            '\u{ad}',
            '\u{61c}',
            '\u{200b}',
            '\u{200d}',
            '\u{200e}',
            '\u{2028}',
            '\u{202e}',
            '\u{2066}',
            '\u{2069}',
            '\u{2060}',
            '\u{3000}',
            '\u{3164}',
            '\u{fe0f}',
            '\u{feff}',
            '\u{fffe}',
            '\u{e000}',
            '\u{e0041}',
            '\u{10fffd}',
        ] {
            assert!(is_deceptive(character), "{:04x}", u32::from(character));
        }
        for character in [' ', 'a', 'Z', '0', 'ä', 'ß', '€', '—', '“', '中', 'ſ'] {
            assert!(!is_deceptive(character), "{character}");
        }
    }

    #[test]
    fn a_text_taken_from_a_source_holds_nothing_deceptive_and_is_not_too_long() {
        let taken = |text: &str, most: usize| shown_text(text, most);
        assert_eq!(
            taken("The slope,  below zero.", 100),
            "The slope,  below zero."
        );
        assert_eq!(
            taken("\tThe\tslope\u{a0}\u{2714}\u{fe0f}", 100),
            "The slope \u{2714}"
        );
        assert_eq!(taken("a\u{202e}b\u{200b}c", 100), "abc");
        assert_eq!(taken("\u{200b}\u{a0}", 100), "");
        assert_eq!(taken("a\u{E4}", 2), "a", "a character is never cut");
        assert_eq!(taken("ab cd", 3), "ab");
    }
}
