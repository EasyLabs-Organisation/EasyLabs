//! Characters a text from outside must not carry where a person reads it or a terminal
//! receives it.

/// Whether `c` is a control character, or a character that changes the direction of the
/// text around it or is not drawn at all.
///
/// Control characters (line breaks, tab, escape, delete and the C1 range) make a terminal
/// act and break a line of text apart. Direction marks and overrides reorder what is shown,
/// so that `report<RLO>fdp.exe` reads as `reportexe.pdf`. Invisible characters (zero-width
/// spaces and joiners, the byte order mark, the soft hyphen, line and paragraph separators,
/// tag characters, the variation selectors U+FE00 to U+FE0F and U+E0100 to U+E01EF) hide
/// that two texts differ.
pub(crate) fn is_hidden_or_control(c: char) -> bool {
    c.is_control()
        || matches!(
            c,
            '\u{AD}'
                | '\u{34F}'
                | '\u{61C}'
                | '\u{115F}'
                | '\u{1160}'
                | '\u{17B4}'
                | '\u{17B5}'
                | '\u{180E}'
                | '\u{200B}'..='\u{200F}'
                | '\u{2028}'..='\u{202E}'
                | '\u{2060}'..='\u{206F}'
                | '\u{3164}'
                | '\u{FE00}'..='\u{FE0F}'
                | '\u{FEFF}'
                | '\u{FFA0}'
                | '\u{FFF0}'..='\u{FFFB}'
                | '\u{1D173}'..='\u{1D17A}'
                | '\u{E0000}'..='\u{E007F}'
                | '\u{E0100}'..='\u{E01EF}'
        )
}

#[cfg(test)]
mod tests {
    use super::is_hidden_or_control;

    #[test]
    fn controls_marks_and_invisible_characters_are_found() {
        for c in [
            '\0',
            '\n',
            '\r',
            '\t',
            '\u{1b}',
            '\u{7f}',
            '\u{85}',
            '\u{9b}',
            '\u{AD}',
            '\u{61C}',
            '\u{200B}',
            '\u{200D}',
            '\u{200E}',
            '\u{200F}',
            '\u{2028}',
            '\u{2029}',
            '\u{202A}',
            '\u{202E}',
            '\u{2060}',
            '\u{2066}',
            '\u{2069}',
            '\u{FEFF}',
            '\u{E0001}',
            '\u{E007F}',
        ] {
            assert!(is_hidden_or_control(c), "{:?}", c);
        }
    }

    #[test]
    fn ordinary_letters_signs_and_spaces_are_not() {
        for c in "aZ09 ÄöüßéñçøłЖж漢字–—€$'\"`.,;:!?()[]{}<>|&%#@~^+-=*/\\_ \u{A0}".chars()
        {
            assert!(!is_hidden_or_control(c), "{:?}", c);
        }
    }
}
