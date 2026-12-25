//! Keys that say when two entries are the same: SHA-256 over the text with all runs of
//! white space made one space, cut to 16 bytes.

use serde_json::{Map, Value};
use sha2::{Digest, Sha256};

/// The key of an entry or a unit. 16 bytes of SHA-256 make an accidental match between two
/// different texts practically impossible.
pub(crate) type Key = [u8; 16];

/// The first 16 bytes of `digest`.
fn shorten(digest: &[u8]) -> Key {
    let mut key = [0; 16];
    for (slot, byte) in key.iter_mut().zip(digest) {
        *slot = *byte;
    }
    key
}

/// The text of `value` with every run of white space made one space, and none at the ends.
pub(crate) fn normalized(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Hashes texts as if they were joined by spaces and then normalized.
pub(crate) struct NormalizedHasher {
    hasher: Sha256,
    started: bool,
}

impl NormalizedHasher {
    /// A hasher that has seen no text.
    pub(crate) fn new() -> Self {
        Self {
            hasher: Sha256::new(),
            started: false,
        }
    }

    /// Adds `text`, separated from what came before by white space.
    pub(crate) fn push(&mut self, text: &str) {
        for word in text.split_whitespace() {
            if self.started {
                self.hasher.update(b" ");
            }
            self.hasher.update(word.as_bytes());
            self.started = true;
        }
    }

    /// The key of everything added.
    pub(crate) fn finish(self) -> Key {
        shorten(&self.hasher.finalize())
    }
}

/// The key of a text.
pub(crate) fn text_key(text: &str) -> Key {
    let mut hasher = NormalizedHasher::new();
    hasher.push(text);
    hasher.finish()
}

/// The key of a JSON value: the order of keys, spacing between tokens and white space
/// inside texts do not change it.
///
/// It is the SHA-256 of the canonical bytes of `easylabs-ir` ([`easylabs_ir::canonical_bytes`])
/// of the value with every text in it normalized, cut to 16 bytes. The bytes are fed to the
/// hash as they are made: neither the normalized value nor its bytes are built. Only one
/// text at a time is normalized into a copy, which is never longer than the line.
pub(crate) fn value_key(value: &Value) -> Key {
    let mut hasher = Sha256::new();
    hash_value(value, &mut hasher);
    shorten(&hasher.finalize())
}

/// The key of a JSON object, under the rule of [`value_key`].
pub(crate) fn object_key(object: &Map<String, Value>) -> Key {
    let mut hasher = Sha256::new();
    hash_object(object, &mut hasher);
    shorten(&hasher.finalize())
}

/// Feeds `hasher` the canonical bytes of `value` with its texts normalized.
fn hash_value(value: &Value, hasher: &mut Sha256) {
    match value {
        Value::String(text) => hash_text(&normalized(text), hasher),
        Value::Array(items) => {
            hasher.update(b"[");
            for (index, item) in items.iter().enumerate() {
                if index > 0 {
                    hasher.update(b",");
                }
                hash_value(item, hasher);
            }
            hasher.update(b"]");
        }
        Value::Object(entries) => hash_object(entries, hasher),
        scalar => hasher.update(scalar.to_string().as_bytes()),
    }
}

/// Feeds `hasher` the canonical bytes of `object`: its keys in byte order.
fn hash_object(object: &Map<String, Value>, hasher: &mut Sha256) {
    let mut keys: Vec<&String> = object.keys().collect();
    keys.sort_unstable();
    hasher.update(b"{");
    for (index, key) in keys.into_iter().enumerate() {
        if index > 0 {
            hasher.update(b",");
        }
        hash_text(key, hasher);
        hasher.update(b":");
        if let Some(item) = object.get(key) {
            hash_value(item, hasher);
        }
    }
    hasher.update(b"}");
}

/// Feeds `hasher` `text` as a JSON string.
fn hash_text(text: &str, hasher: &mut Sha256) {
    /// Writes into the hash.
    struct HashWriter<'a>(&'a mut Sha256);
    impl std::io::Write for HashWriter<'_> {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            self.0.update(bytes);
            Ok(bytes.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    // Writing a string into a hash cannot fail.
    let _ = serde_json::to_writer(HashWriter(hasher), text);
}

/// The most digits a decimal number may have for the JSON reader to tell it from every other
/// number of as many digits: it keeps a number that is no whole number of 64 bits as a
/// floating point number of 64 bits.
const KEPT_DIGITS: usize = 15;

/// `json`, a valid JSON document, with every number the JSON reader may round replaced by a
/// text that holds the number as it is written, or `None` if there is no such number.
///
/// Two long identification numbers that differ in their last digit are the same number for
/// the reader, and entries that differ in nothing else would count as repeats. The texts
/// start with a zero character, so that a number never equals a text of the file.
pub(crate) fn with_exact_numbers(json: &str) -> Option<String> {
    let bytes = json.as_bytes();
    let mut exact = String::new();
    let mut copied = 0;
    let mut at = 0;
    while let Some(&byte) = bytes.get(at) {
        let start = at;
        at += 1;
        match byte {
            b'"' => {
                while let Some(&inner) = bytes.get(at) {
                    at += if inner == b'\\' { 2 } else { 1 };
                    if inner == b'"' {
                        break;
                    }
                }
            }
            b'-' | b'0'..=b'9' => {
                let rest = bytes.get(at..).unwrap_or_default();
                let more = rest.iter().take_while(|byte| is_number_byte(**byte));
                at += more.count();
                let number = json.get(start..at)?;
                if is_rounded(number) {
                    exact.push_str(json.get(copied..start)?);
                    exact.push_str("\"\\u0000");
                    exact.push_str(number);
                    exact.push('"');
                    copied = at;
                }
            }
            _ => {}
        }
    }
    if copied == 0 {
        return None;
    }
    exact.push_str(json.get(copied..)?);
    Some(exact)
}

/// Whether `byte` may stand in a JSON number after its first byte.
fn is_number_byte(byte: u8) -> bool {
    byte.is_ascii_digit() || matches!(byte, b'.' | b'e' | b'E' | b'+' | b'-')
}

/// Whether the JSON reader may take `number` and a number written otherwise for the same.
fn is_rounded(number: &str) -> bool {
    let digits = number
        .bytes()
        .take_while(|byte| !matches!(byte, b'e' | b'E'))
        .filter(u8::is_ascii_digit)
        .skip_while(|digit| *digit == b'0')
        .count();
    digits > KEPT_DIGITS && number.parse::<u64>().is_err() && number.parse::<i64>().is_err()
}

/// The key of a list of keys, in order.
pub(crate) fn combined_key(parts: &[Key]) -> Key {
    let mut hasher = Sha256::new();
    for part in parts {
        hasher.update(part);
    }
    shorten(&hasher.finalize())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn white_space_does_not_change_a_key() {
        assert_eq!(text_key("a b"), text_key("  a \t\r\n b "));
        assert_ne!(text_key("a b"), text_key("ab"));
        assert_ne!(text_key("a b"), text_key("A b"));
        let mut parts = NormalizedHasher::new();
        parts.push("one two");
        parts.push(" three ");
        assert_eq!(parts.finish(), text_key("one two three"));
    }

    /// The key as it was made before: from a normalized copy and its canonical bytes.
    fn key_from_copies(value: &Value) -> Key {
        fn normalize(value: &Value) -> Value {
            match value {
                Value::String(text) => Value::String(normalized(text)),
                Value::Array(items) => Value::Array(items.iter().map(normalize).collect()),
                Value::Object(entries) => Value::Object(
                    entries
                        .iter()
                        .map(|(key, item)| (key.clone(), normalize(item)))
                        .collect(),
                ),
                other => other.clone(),
            }
        }
        shorten(&Sha256::digest(easylabs_ir::canonical_bytes(&normalize(
            value,
        ))))
    }

    #[test]
    fn a_key_made_without_copies_is_the_key_made_from_them() {
        let values = [
            json!({}),
            json!([]),
            json!(""),
            json!({"b": [1, 2.5, -3e-7, true, null, "  x\t y "], "a": {"z": "\u{e9}\"\\\n", "\u{1F600}": []}}),
            json!({"text": "a  b", "nested": [{"k": " v "}, [[]], {}], "n": 18_446_744_073_709_551_615_u64}),
            json!(["\u{0}\u{1f}\u{7f}", "\u{2028}", 0, -0.0, 1.0e300]),
        ];
        for value in values {
            assert_eq!(value_key(&value), key_from_copies(&value), "{value}");
            if let Value::Object(object) = &value {
                assert_eq!(object_key(object), key_from_copies(&value), "{value}");
            }
        }
    }

    #[test]
    fn only_numbers_the_reader_rounds_are_kept_as_they_are_written() {
        for exact in [
            r#"{"a": 1, "b": -2.5e3, "c": [0.1, 123456789012345]}"#,
            r#"{"max": 18446744073709551615, "min": -9223372036854775808}"#,
            r#"{"text": "34028236692093846340", "said": "\"34028236692093846340"}"#,
            r#"{"small": 0.000000000000000000001}"#,
        ] {
            assert_eq!(with_exact_numbers(exact), None, "{exact}");
        }
        assert_eq!(
            with_exact_numbers(r#"{"id":34028236692093846340,"x":[-1.2345678901234567,2]}"#),
            Some(
                r#"{"id":"\u000034028236692093846340","x":["\u0000-1.2345678901234567",2]}"#
                    .to_owned()
            )
        );
    }

    #[test]
    fn key_order_and_spacing_inside_texts_do_not_change_a_json_key() {
        let first = json!({"a": "x  y", "b": [1, " z"]});
        let second = json!({"b": [1, "z"], "a": "x y"});
        assert_eq!(value_key(&first), value_key(&second));
        assert_ne!(value_key(&json!({"a": 1})), value_key(&json!({"a": "1"})));
    }
}
