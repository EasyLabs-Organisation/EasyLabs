//! Names for the places of a JSON file, unique within the file and short enough to show.
//!
//! A key made of ASCII letters, digits, `_` and `-` is written after a dot (`training.lr`);
//! any other key in brackets as a JSON text (`files["train.txt"]`, `a["b.c"]`), so that a
//! key with a dot is never mistaken for two levels. An item of a list is written as its
//! position in brackets (`nodes[3]`). A key longer than
//! [`PREVIEW_CHARACTERS`](easylabs_ir::PREVIEW_CHARACTERS) characters is cut and gets its
//! position in its object after `#` (`["aaa…"#2]`); the keys of one object differ, so the
//! position keeps the name unique.

use crate::redact::redact_key;
use easylabs_ir::PREVIEW_CHARACTERS;

/// Whether `key` is written after a dot.
pub(crate) fn is_plain(key: &str) -> bool {
    !key.is_empty()
        && key.len() <= PREVIEW_CHARACTERS
        && key
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-'))
}

/// The place of the field `key`, the `position`-th key of the object at `parent` (empty
/// for the whole file).
pub(crate) fn key(parent: &str, key: &str, position: usize) -> String {
    let key = redact_key(key);
    let key = key.as_ref();
    if is_plain(key) {
        return if parent.is_empty() {
            key.to_owned()
        } else {
            format!("{parent}.{key}")
        };
    }
    let cut = key.chars().count() > PREVIEW_CHARACTERS;
    let shown: String = key.chars().take(PREVIEW_CHARACTERS).collect();
    let quoted = serde_json::Value::from(shown).to_string();
    if cut {
        let open = quoted.strip_suffix('"').unwrap_or(&quoted);
        format!("{parent}[{open}…\"#{position}]")
    } else {
        format!("{parent}[{quoted}]")
    }
}

/// The place of the `index`-th item of the list at `parent`.
pub(crate) fn index(parent: &str, index: usize) -> String {
    format!("{parent}[{index}]")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_with_a_dot_is_not_two_levels() {
        assert_eq!(key("", "training", 0), "training");
        assert_eq!(key("training", "lr", 3), "training.lr");
        assert_eq!(key("a", "b.c", 0), "a[\"b.c\"]");
        assert_ne!(key("a", "b.c", 0), key(&key("a", "b", 0), "c", 0));
        assert_eq!(key("", "", 0), "[\"\"]");
        assert_eq!(key("x", "say \"hi\"", 1), "x[\"say \\\"hi\\\"\"]");
        assert_eq!(index("nodes", 3), "nodes[3]");
    }

    #[test]
    fn a_fixed_name_is_shown_as_it_is_and_another_key_cleaned() {
        let names = [("runner".to_owned(), "<user>")];
        let _redaction = crate::redact::Redaction::install_with(&[], &names);
        assert_eq!(key("payload", "runner_sha256", 0), "payload.runner_sha256");
        assert_eq!(key("", "runner_notes", 0), "[\"<user>_notes\"]");
    }

    #[test]
    fn a_long_key_is_cut_and_keeps_its_position() {
        let long = "k".repeat(2000);
        let first = key("", &long, 0);
        let other = key("", &format!("{long}x"), 1);
        assert!(first.chars().count() < PREVIEW_CHARACTERS + 10, "{first}");
        assert!(first.ends_with("…\"#0]"), "{first}");
        assert_ne!(first, other);
    }
}
