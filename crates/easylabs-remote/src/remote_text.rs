//! The one place that decides which text of a remote may be shown as it is.
//!
//! A server or a machine may send text that changes how the text around it is shown:
//! escape sequences of a terminal, line breaks of their own, and the controls of the
//! writing direction that let a text read differently than it is (`U+202E` and its
//! kin). Two rules, both made here:
//!
//! - Data of the remote that stays data (a name of a machine or a graphics card, a
//!   measurement, a frame of the worker, a string in an event) holds none of them; it is
//!   refused otherwise. Line breaks and tabs that an event may hold are the business of
//!   `easylabs-ir`, which checks the events.
//! - Free text of the remote (the output of a command, what a kernel or the SSH client
//!   said) never goes into a message, an error or a record. It is kept as
//!   [`RemoteText`](crate::RemoteText): cut to a fixed length, and shown only with these
//!   characters written as `\u{...}`.

/// Whether `character` changes the direction or the lines of the text around it: the
/// marks, embeddings, overrides and isolates of the writing direction, and the line and
/// paragraph separators.
pub(crate) fn changes_layout(character: char) -> bool {
    matches!(
        character,
        '\u{061c}'
            | '\u{200e}'
            | '\u{200f}'
            | '\u{2028}'
            | '\u{2029}'
            | '\u{202a}'..='\u{202e}'
            | '\u{2066}'..='\u{2069}'
    )
}

/// Whether `character` may not stand in a single line of text of a remote: a control
/// character (escape sequences start with one) or one that [`changes_layout`].
pub(crate) fn is_unsafe(character: char) -> bool {
    character.is_control() || changes_layout(character)
}

/// Checks a single line of data of a remote: no unsafe character, at most `max_bytes`.
pub(crate) fn check_line(text: &str, max_bytes: usize) -> Result<(), &'static str> {
    if text.len() > max_bytes {
        return Err("it is longer than allowed");
    }
    if text.chars().any(is_unsafe) {
        return Err("it holds a control character or one that changes the direction of text");
    }
    Ok(())
}

/// Checks a name a remote gave something that goes into an address or a path: not empty,
/// at most `max_bytes`, only ASCII letters, digits, `.`, `_` and `-`, and not `.` or `..`
/// (which an address or a path would read as a step).
pub(crate) fn check_plain_name(text: &str, max_bytes: usize) -> Result<(), &'static str> {
    if text.is_empty() || text.len() > max_bytes {
        return Err("it is empty or longer than allowed");
    }
    if text == "." || text == ".." {
        return Err("it is . or ..");
    }
    if !text
        .bytes()
        .all(|byte| byte.is_ascii_alphanumeric() || b"._-".contains(&byte))
    {
        return Err("it holds other characters than ASCII letters, digits, '.', '_' and '-'");
    }
    Ok(())
}

/// The first string (key or value) in `value` that holds a character that
/// [`changes_layout`], if any.
pub(crate) fn layout_change_in(value: &serde_json::Value) -> Option<&str> {
    match value {
        serde_json::Value::String(text) => text.chars().any(changes_layout).then_some(text),
        serde_json::Value::Array(items) => items.iter().find_map(layout_change_in),
        serde_json::Value::Object(fields) => fields.iter().find_map(|(key, value)| {
            if key.chars().any(changes_layout) {
                Some(key.as_str())
            } else {
                layout_change_in(value)
            }
        }),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::{check_line, check_plain_name};
    use crate::RemoteText;

    #[test]
    fn unsafe_characters_are_written_out_and_long_text_is_cut() {
        assert_eq!(
            RemoteText::new("a\u{1b}[2Jb\u{202e}c\nd").shown(),
            "a\\u{1b}[2Jb\\u{202e}c\\u{a}d"
        );
        let long = RemoteText::new("x".repeat(RemoteText::MAX_BYTES + 50));
        assert_eq!(long.len(), RemoteText::MAX_BYTES);
        assert!(check_line("Tesla T4", 64).is_ok());
        for bad in ["T4\u{1b}", "T4\u{2066}", "T4\u{85}", "T4\u{2028}"] {
            assert!(check_line(bad, 64).is_err(), "{bad:?}");
        }
        assert!(check_line(&"x".repeat(65), 64).is_err());
        assert!(check_plain_name("rt-1_a.b", 255).is_ok());
        for bad in ["", "a/b", "a b", "a\u{1b}", "ä", ".", ".."] {
            assert!(check_plain_name(bad, 255).is_err(), "{bad:?}");
        }
        assert!(check_plain_name("...", 255).is_ok());
        assert!(check_plain_name(&"a".repeat(256), 255).is_err());
    }
}
