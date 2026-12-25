//! Text from places that are not trusted: the output of a worker, a file of a project.

use easylabs_ir::ParamValue;

/// The mark that ends a text that was shortened.
pub(crate) const SHORTENED: &str = "...";

/// The most bytes of one text the core passes on to its caller, a log or a terminal: a
/// message with its code, a name, a value of a list. Every text that comes from a file, a
/// worker or a request is cleaned and cut to it ([`shown`], [`shown_lines`]).
pub(crate) const MAX_SHOWN_BYTES: usize = 8_192;

/// The most bytes of a code the core passes on.
pub(crate) const MAX_CODE_BYTES: usize = 64;

/// Whether `character` is a control character or one that hides text or turns its
/// direction around: such a character makes a text read otherwise than it is. The one list
/// of such characters is [`easylabs_ir::is_hidden`].
pub(crate) fn hides(character: char) -> bool {
    easylabs_ir::is_hidden(character)
}

/// `text` with every control character and every character that hides text or turns its
/// direction around replaced by `?`, line breaks and tabs kept only with `keep_lines`, and
/// at most `max_bytes` bytes long; a shortened text ends in `...` (or in as many dots as
/// fit, below 3 bytes).
///
/// A worker or a file may write anything; what reaches a terminal or a log goes through
/// this function, so that no control sequence passes and no name reads otherwise than it
/// is.
pub fn clean_text(text: &str, keep_lines: bool, max_bytes: usize) -> String {
    let mut cleaned = String::with_capacity(text.len().min(max_bytes));
    for character in text.chars() {
        let kept = !hides(character) || (keep_lines && matches!(character, '\n' | '\t'));
        let character = if kept { character } else { '?' };
        if cleaned.len() + character.len_utf8() > max_bytes {
            let mark = SHORTENED
                .get(..max_bytes.min(SHORTENED.len()))
                .unwrap_or_default();
            let mut end = max_bytes.saturating_sub(mark.len()).min(cleaned.len());
            while !cleaned.is_char_boundary(end) {
                end -= 1;
            }
            cleaned.truncate(end);
            cleaned.push_str(mark);
            return cleaned;
        }
        cleaned.push(character);
    }
    cleaned
}

/// `text` as one line the core passes on: no control character, at most
/// [`MAX_SHOWN_BYTES`].
pub(crate) fn shown(text: &str) -> String {
    clean_text(text, false, MAX_SHOWN_BYTES)
}

/// `text` as a message the core passes on: no control character but line breaks and tabs,
/// at most `max_bytes` and never more than [`MAX_SHOWN_BYTES`].
pub(crate) fn shown_lines(text: &str, max_bytes: usize) -> String {
    clean_text(text, true, max_bytes.min(MAX_SHOWN_BYTES))
}

/// A code and a message from a file or a worker as the core passes them on: the code on
/// one line, the message cut so that both, written as `code: message`, fit in
/// [`MAX_SHOWN_BYTES`].
pub(crate) fn shown_failure(code: &str, message: &str) -> (String, String) {
    let code = clean_text(code, false, MAX_CODE_BYTES);
    let room = MAX_SHOWN_BYTES.saturating_sub(code.len() + 2);
    let message = shown_lines(message, room);
    (code, message)
}

/// A value of a parameter as the core passes it on: a text cleaned and shortened.
pub(crate) fn shown_value(value: &ParamValue) -> ParamValue {
    match value {
        ParamValue::Text(text) => ParamValue::Text(shown(text)),
        other => other.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::clean_text;

    #[test]
    fn control_characters_are_replaced_and_lines_kept_on_request() {
        assert_eq!(
            clean_text("a\u{1b}[31mb\r\nc\td", true, 100),
            "a?[31mb?\nc\td"
        );
        assert_eq!(clean_text("a\nb\tc", false, 100), "a?b?c");
    }

    #[test]
    fn characters_that_hide_text_or_turn_it_around_are_replaced() {
        for hidden in [
            '\u{200b}', '\u{200e}', '\u{200f}', '\u{202a}', '\u{202e}', '\u{2066}', '\u{2069}',
            '\u{feff}',
        ] {
            assert_eq!(
                clean_text(&format!("evil{hidden}nosj.json"), true, 100),
                "evil?nosj.json",
                "{:?}",
                hidden
            );
        }
        assert_eq!(clean_text("Grüße, 日本", false, 100), "Grüße, 日本");
    }

    #[test]
    fn a_long_text_is_shortened_at_a_character_boundary() {
        assert_eq!(clean_text("abcdefghij", false, 10), "abcdefghij");
        assert_eq!(clean_text("abcdefghijk", false, 10), "abcdefg...");
        let shortened = clean_text("ääääää", false, 8);
        assert!(shortened.len() <= 8, "{shortened}");
        assert!(shortened.ends_with("..."));
    }

    #[test]
    fn no_shortened_text_is_longer_than_its_limit() {
        for text in ["", "a", "abcdef", "ääää", "😀😀😀", "\u{1b}[31m\u{7}x"] {
            for keep_lines in [false, true] {
                for max in 0..12 {
                    let cleaned = clean_text(text, keep_lines, max);
                    assert!(cleaned.len() <= max, "{text:?} {max}: {cleaned:?}");
                    assert!(!cleaned.contains('\u{1b}'), "{text:?} {max}: {cleaned:?}");
                }
            }
        }
        assert_eq!(clean_text("abcdef", false, 2), "..");
        assert_eq!(clean_text("abcdef", false, 0), "");
    }
}
