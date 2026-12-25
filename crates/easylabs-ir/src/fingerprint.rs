//! The identity of a piece of data: SHA-256 over its bytes.

use serde_json::Value;
use sha2::{Digest, Sha256};

/// SHA-256 of `data` as 64 lower-case hex digits.
pub fn fingerprint(data: &[u8]) -> String {
    format!("{:x}", Sha256::digest(data))
}

/// The one byte form of a JSON value: keys in byte order, no spacing.
///
/// Two files that say the same thing in a different key order or with different spacing
/// have the same canonical bytes, and so the same fingerprint.
pub fn canonical_bytes(value: &Value) -> Vec<u8> {
    let mut out = Vec::new();
    write_canonical(value, &mut out);
    out
}

fn write_canonical(value: &Value, out: &mut Vec<u8>) {
    match value {
        Value::Array(items) => {
            out.push(b'[');
            for (index, item) in items.iter().enumerate() {
                if index > 0 {
                    out.push(b',');
                }
                write_canonical(item, out);
            }
            out.push(b']');
        }
        Value::Object(entries) => {
            let mut keys: Vec<&String> = entries.keys().collect();
            keys.sort_unstable();
            out.push(b'{');
            for (index, key) in keys.into_iter().enumerate() {
                if index > 0 {
                    out.push(b',');
                }
                write_scalar(&Value::String(key.clone()), out);
                out.push(b':');
                write_canonical(&entries[key], out);
            }
            out.push(b'}');
        }
        scalar => write_scalar(scalar, out),
    }
}

/// Writes a value that holds no other value. Writing such a value into memory cannot fail.
fn write_scalar(value: &Value, out: &mut Vec<u8>) {
    out.extend_from_slice(value.to_string().as_bytes());
}

/// Fingerprint of the canonical form of `value`.
pub fn fingerprint_json(value: &Value) -> String {
    fingerprint(&canonical_bytes(value))
}
