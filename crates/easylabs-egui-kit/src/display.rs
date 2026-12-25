//! Texts from outside (names and folders of projects, titles from layout files, messages of
//! the core and of the system) as the window shows them: without characters that hide what
//! the text is.

use std::borrow::Cow;

/// Whether `c` is a control character, or a character that changes the direction of the
/// text around it or is not drawn at all.
///
/// Control characters (line breaks, tab, escape, delete and the C1 range) break a line of
/// text apart. Direction marks and overrides reorder what is shown, so that
/// `report<RLO>fdp.exe` reads as `reportexe.pdf`. Invisible characters (zero-width spaces
/// and joiners, the byte order mark, the soft hyphen, line and paragraph separators, tag
/// characters) hide that two texts differ.
pub fn is_hidden_or_control(c: char) -> bool {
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
                | '\u{FEFF}'
                | '\u{FFA0}'
                | '\u{FFF0}'..='\u{FFFB}'
                | '\u{1D173}'..='\u{1D17A}'
                | '\u{E0000}'..='\u{E007F}'
        )
}

/// The joiners some scripts and emoji need to be written correctly; they reorder nothing.
fn is_joiner(c: char) -> bool {
    matches!(c, '\u{200C}' | '\u{200D}')
}

/// `text` as one line for the screen: line breaks, tabs and other control characters
/// become a space, characters that turn the text around or are not drawn are left out.
/// The joiners U+200C and U+200D stay. Borrows `text` when nothing changes.
pub fn one_line(text: &str) -> Cow<'_, str> {
    let changes = |c: char| is_hidden_or_control(c) && !is_joiner(c);
    if !text.chars().any(changes) {
        return Cow::Borrowed(text);
    }
    let mut shown = String::with_capacity(text.len());
    for c in text.chars() {
        if c.is_control() || matches!(c, '\u{2028}' | '\u{2029}') {
            shown.push(' ');
        } else if !changes(c) {
            shown.push(c);
        }
    }
    Cow::Owned(shown)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_plain_text_is_borrowed() {
        assert!(matches!(one_line("Demo – Ä漢"), Cow::Borrowed(_)));
    }

    #[test]
    fn breaks_become_spaces_and_hidden_characters_go() {
        assert_eq!(one_line("a\nb\r\tc\u{1b}d"), "a b  c d");
        assert_eq!(one_line("report\u{202E}fdp.exe"), "reportfdp.exe");
        assert_eq!(
            one_line("x\u{200B}\u{FEFF}\u{2066}\u{061C}\u{E0041}y"),
            "xy"
        );
        assert_eq!(one_line("x\u{2028}y"), "x y");
        assert_eq!(
            one_line("\u{1F469}\u{200D}\u{1F4BB}"),
            "\u{1F469}\u{200D}\u{1F4BB}"
        );
    }
}
