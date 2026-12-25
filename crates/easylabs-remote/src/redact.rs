//! The one filter for secrets. Every text that comes back from a server or a machine and
//! may repeat a secret of this crate goes through [`without_secrets`] (or its byte form)
//! before anyone reads it: answers of the API and of the sign-in, the messages and output
//! of a kernel.
//!
//! It is the second line of defence, and a best effort only. The first line is that no
//! such text ever becomes part of an error, a record or a log line (see
//! [`crate::closed`]): text of a remote reaches a person only as a [`crate::RemoteText`],
//! apart from every error. The filter then hides the forms of a secret listed below in
//! that text; a form it does not know (an encoding not listed here, a secret shorter than
//! [`SHORTEST_SECRET`] bytes, a secret split over two lines of output) stays visible. A
//! secret of four or more bytes is also hidden inside a longer word.
//!
//! A server may write a secret back in another form than it was sent, so the filter does
//! not look for one spelling. It reads the text unit by unit, each unit standing for the
//! bytes it encodes, and hides every run of units that spells a secret, in any mix of:
//!
//! - the bytes themselves, ASCII letters in either case;
//! - percent-encoding with upper- or lower-case hex digits, also encoded again (`%252F`),
//!   and `+` for a space;
//! - escapes of JSON and similar formats: `\/`, `\"`, `\\`, `\uXXXX` (also surrogate
//!   pairs), `\xXX`, each also with its backslash escaped again (`\\/`, `\\u002f`);
//! - HTML character references: `&#47;`, `&#x2f;` and the named ones for `&<>"'/+=`;
//! - any of these escapes whose start is itself escaped, in any of these forms, up to
//!   three times (`\u005cu002f`, `%5Cu002f`, `&amp;#47;`).
//!
//! Base64 of a secret, at any of the three positions it can start at in a longer text, in
//! the standard and in the URL alphabet, is hidden as well. Secrets shorter than
//! [`SHORTEST_SECRET`] bytes are not looked for: they would hide ordinary words.

use base64::Engine;
use std::collections::HashSet;

/// The shortest secret that is looked for, in bytes.
pub(crate) const SHORTEST_SECRET: usize = 4;

/// What stands in the place of a secret.
pub(crate) const HIDDEN: &str = "<hidden>";

/// How many backslashes in a row still count as one escape (an escape of an escape of an
/// escape).
const MOST_BACKSLASHES: usize = 4;

/// How many times a percent sign may itself be percent-encoded (`%25`) in one unit.
const MOST_PERCENT_LEVELS: usize = 3;

/// The named HTML references a secret may hold.
const NAMED: &[(&str, u8)] = &[
    ("amp;", b'&'),
    ("lt;", b'<'),
    ("gt;", b'>'),
    ("quot;", b'"'),
    ("apos;", b'\''),
    ("sol;", b'/'),
    ("plus;", b'+'),
    ("equals;", b'='),
];

/// `text` with every secret of `secrets` replaced by `<hidden>`, in any form.
pub(crate) fn without_secrets(text: &str, secrets: &[&str]) -> String {
    let bytes = without_secrets_in_bytes(text.as_bytes(), secrets);
    match String::from_utf8(bytes) {
        Ok(text) => text,
        Err(error) => String::from_utf8_lossy(error.as_bytes()).into_owned(),
    }
}

/// `bytes` with every secret of `secrets` replaced by `<hidden>`, in any form.
pub(crate) fn without_secrets_in_bytes(bytes: &[u8], secrets: &[&str]) -> Vec<u8> {
    let mut wanted: Vec<&[u8]> = secrets
        .iter()
        .map(|secret| secret.as_bytes())
        .filter(|secret| secret.len() >= SHORTEST_SECRET)
        .collect();
    // A secret may hold another one: the longer goes first.
    wanted.sort_by_key(|secret| std::cmp::Reverse(secret.len()));
    wanted.dedup();
    let mut out = bytes.to_vec();
    for secret in wanted {
        out = replace_spelled(&out, secret);
        for core in base64_cores(secret) {
            out = replace_exact(&out, core.as_bytes());
        }
    }
    out
}

/// How often the start of an escape may itself be escaped (`\u005cu002f` is `\u002f`
/// escaped once more, `&amp;#47;` is `&#47;`).
const MOST_NESTING: usize = 3;

/// How many bytes after an escaped start of an escape are read for the escape it starts.
const NESTED_WINDOW: usize = 48;

/// The units that may start at `at`: the bytes each stands for and its length in `text`.
fn units_at(text: &[u8], at: usize) -> Vec<(Vec<u8>, usize)> {
    units_nested(text, at, MOST_NESTING)
}

/// [`direct_units`], and for a unit that stands for the start of an escape (`\`, `%`,
/// `&`), the escapes it starts together with the bytes after it.
fn units_nested(text: &[u8], at: usize, depth: usize) -> Vec<(Vec<u8>, usize)> {
    let mut units = direct_units(text, at);
    if depth == 0 {
        return units;
    }
    let mut nested = Vec::new();
    for (bytes, length) in &units {
        let starts_escape = *length > 1 && matches!(bytes[..], [b'\\' | b'%' | b'&']);
        if !starts_escape {
            continue;
        }
        let after = at + length;
        let end = after.saturating_add(NESTED_WINDOW).min(text.len());
        let mut window = bytes.clone();
        window.extend_from_slice(&text[after..end]);
        for (inner, inner_length) in units_nested(&window, 0, depth - 1) {
            if inner_length > 1 {
                nested.push((inner, length + inner_length - 1));
            }
        }
    }
    units.extend(nested);
    units
}

/// The units that start at `at` in one reading.
fn direct_units(text: &[u8], at: usize) -> Vec<(Vec<u8>, usize)> {
    let mut units = vec![(vec![text[at]], 1)];
    match text[at] {
        b'%' => percent_units(text, at, &mut units),
        b'\\' => backslash_units(text, at, &mut units),
        b'&' => reference_units(text, at, &mut units),
        b'+' => units.push((vec![b' '], 1)),
        _ => {}
    }
    units
}

fn hex_value(byte: u8) -> Option<u8> {
    char::from(byte)
        .to_digit(16)
        .and_then(|digit| u8::try_from(digit).ok())
}

fn hex_byte(text: &[u8], at: usize) -> Option<u8> {
    let high = hex_value(*text.get(at)?)?;
    let low = hex_value(*text.get(at + 1)?)?;
    Some(high * 16 + low)
}

/// `%XX`, and `%25XX`, `%2525XX`, ... for a percent sign that was encoded again.
fn percent_units(text: &[u8], at: usize, units: &mut Vec<(Vec<u8>, usize)>) {
    let mut position = at + 1;
    for _ in 0..=MOST_PERCENT_LEVELS {
        let Some(byte) = hex_byte(text, position) else {
            return;
        };
        units.push((vec![byte], position + 2 - at));
        if byte != b'%' {
            return;
        }
        position += 2;
    }
}

fn hex_number(text: &[u8], at: usize, digits: usize) -> Option<u32> {
    let mut value = 0u32;
    for offset in 0..digits {
        value = value * 16 + u32::from(hex_value(*text.get(at + offset)?)?);
    }
    Some(value)
}

/// A `\uXXXX` escape after `backslashes` backslashes at `at`: the character and the
/// length, a surrogate pair included.
fn unicode_escape(text: &[u8], at: usize, backslashes: usize) -> Option<(char, usize)> {
    let first = hex_number(text, at + backslashes + 1, 4)?;
    let length = backslashes + 5;
    if let Some(character) = char::from_u32(first) {
        return Some((character, length));
    }
    // A high surrogate followed by the low one, written the same way.
    if !(0xD800..0xDC00).contains(&first) {
        return None;
    }
    let next = at + length;
    let marker = text.get(next..next + backslashes + 1)?;
    if !marker[..backslashes].iter().all(|byte| *byte == b'\\') || marker[backslashes] != b'u' {
        return None;
    }
    let second = hex_number(text, next + backslashes + 1, 4)?;
    if !(0xDC00..0xE000).contains(&second) {
        return None;
    }
    let code = 0x10000 + ((first - 0xD800) << 10) + (second - 0xDC00);
    char::from_u32(code).map(|character| (character, length * 2))
}

/// Escapes that start with one or more backslashes.
fn backslash_units(text: &[u8], at: usize, units: &mut Vec<(Vec<u8>, usize)>) {
    let run = text[at..]
        .iter()
        .take(MOST_BACKSLASHES + 1)
        .take_while(|byte| **byte == b'\\')
        .count();
    // `\\` is one backslash.
    if run >= 2 {
        units.push((vec![b'\\'], 2));
    }
    for backslashes in 1..=run.min(MOST_BACKSLASHES) {
        let Some(&kind) = text.get(at + backslashes) else {
            continue;
        };
        match kind {
            b'/' | b'"' | b'\'' => units.push((vec![kind], backslashes + 1)),
            b'u' => {
                if let Some((character, length)) = unicode_escape(text, at, backslashes) {
                    let mut buffer = [0u8; 4];
                    let encoded = character.encode_utf8(&mut buffer).as_bytes().to_vec();
                    units.push((encoded, length));
                }
            }
            b'x' => {
                if let Some(byte) = hex_byte(text, at + backslashes + 1) {
                    units.push((vec![byte], backslashes + 3));
                }
            }
            _ => {}
        }
    }
}

/// `&#NN;`, `&#xNN;` and the named references.
fn reference_units(text: &[u8], at: usize, units: &mut Vec<(Vec<u8>, usize)>) {
    let rest = &text[at + 1..];
    if let Some(number) = rest.strip_prefix(b"#") {
        let (digits, radix) = match number.first() {
            Some(b'x' | b'X') => (&number[1..], 16),
            _ => (number, 10),
        };
        let length = digits
            .iter()
            .take(8)
            .take_while(|byte| char::from(**byte).is_digit(radix))
            .count();
        if length == 0 || digits.get(length) != Some(&b';') {
            return;
        }
        let value = std::str::from_utf8(&digits[..length])
            .ok()
            .and_then(|text| u32::from_str_radix(text, radix).ok())
            .and_then(char::from_u32);
        if let Some(character) = value {
            let mut buffer = [0u8; 4];
            let encoded = character.encode_utf8(&mut buffer).as_bytes().to_vec();
            let prefix = if radix == 16 { 3 } else { 2 };
            units.push((encoded, 1 + prefix + length));
        }
        return;
    }
    for (name, byte) in NAMED {
        if rest.len() >= name.len() && rest[..name.len()].eq_ignore_ascii_case(name.as_bytes()) {
            units.push((vec![*byte], 1 + name.len()));
        }
    }
}

/// Whether `found` spells the bytes of the secret from `from` on (ASCII letters in either
/// case).
fn spells(secret: &[u8], from: usize, found: &[u8]) -> bool {
    secret
        .get(from..from + found.len())
        .is_some_and(|wanted| wanted.eq_ignore_ascii_case(found))
}

/// The end of a run of units from `at` that spells `secret` from `index` on, if there is
/// one. `failed` remembers the states that lead nowhere, so that no state is tried twice.
fn spelled_end(
    text: &[u8],
    at: usize,
    secret: &[u8],
    index: usize,
    failed: &mut HashSet<(usize, usize)>,
) -> Option<usize> {
    if index == secret.len() {
        return Some(at);
    }
    if at >= text.len() || failed.contains(&(at, index)) {
        return None;
    }
    // The longest unit first: an escape is more likely meant than its first byte.
    let mut units = units_at(text, at);
    units.sort_by_key(|(_, length)| std::cmp::Reverse(*length));
    for (bytes, length) in units {
        if spells(secret, index, &bytes)
            && let Some(end) = spelled_end(text, at + length, secret, index + bytes.len(), failed)
        {
            return Some(end);
        }
    }
    failed.insert((at, index));
    None
}

/// `text` with every run of units that spells `secret` replaced by `<hidden>`.
fn replace_spelled(text: &[u8], secret: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(text.len());
    let mut at = 0;
    while at < text.len() {
        // Cheap test first: the first unit has to stand for the first byte of the secret.
        let starts = units_at(text, at)
            .iter()
            .any(|(bytes, _)| spells(secret, 0, &bytes[..bytes.len().min(secret.len())]));
        let end = if starts {
            spelled_end(text, at, secret, 0, &mut HashSet::new())
        } else {
            None
        };
        match end {
            Some(end) if end > at => {
                out.extend_from_slice(HIDDEN.as_bytes());
                at = end;
            }
            _ => {
                out.push(text[at]);
                at += 1;
            }
        }
    }
    out
}

fn replace_exact(text: &[u8], needle: &[u8]) -> Vec<u8> {
    if needle.is_empty() || text.len() < needle.len() {
        return text.to_vec();
    }
    let mut out = Vec::with_capacity(text.len());
    let mut at = 0;
    while at < text.len() {
        if text[at..].starts_with(needle) {
            out.extend_from_slice(HIDDEN.as_bytes());
            at += needle.len();
        } else {
            out.push(text[at]);
            at += 1;
        }
    }
    out
}

/// The base64 letters that only the secret decides, for each of the three positions at
/// which it can start in a longer encoded text, in both alphabets. Letters at the edges
/// that depend on the bytes around the secret are left out; cores shorter than 8 letters
/// are not looked for.
fn base64_cores(secret: &[u8]) -> Vec<String> {
    let mut cores = Vec::new();
    for offset in 0..3usize {
        let mut padded = vec![0u8; offset];
        padded.extend_from_slice(secret);
        let total_bits = padded.len() * 8;
        let first = (offset * 8).div_ceil(6);
        let last = total_bits / 6;
        for engine in [
            base64::engine::general_purpose::STANDARD_NO_PAD,
            base64::engine::general_purpose::URL_SAFE_NO_PAD,
        ] {
            let encoded = engine.encode(&padded);
            if let Some(core) = encoded.get(first..last.min(encoded.len()))
                && core.len() >= 8
            {
                cores.push(core.to_owned());
            }
        }
    }
    cores.sort();
    cores.dedup();
    cores
}

#[cfg(test)]
mod tests {
    use super::{HIDDEN, without_secrets};

    #[test]
    fn plain_text_around_secrets_stays_as_it_is() {
        // Made up, and written in two parts: whoever scans this file for keys finds none.
        let secrets = [concat!("1/", "/0abc/def")];
        assert_eq!(
            without_secrets(
                concat!("a 1/", "/0ABC/DEF b %31%2f%2F0abc%2fdef c"),
                &secrets
            ),
            format!("a {HIDDEN} b {HIDDEN} c")
        );
        assert_eq!(
            without_secrets("100% sure & \\ done", &secrets),
            "100% sure & \\ done"
        );
        assert_eq!(
            without_secrets("abc", &["abc"]),
            "abc",
            "too short to look for"
        );
        // A secret that holds the characters of an escape is still found as it is.
        assert_eq!(
            without_secrets("x %25ab\\u0025 y", &["%25ab\\u0025"]),
            format!("x {HIDDEN} y")
        );
    }

    #[test]
    fn a_secret_split_between_two_forms_and_in_base64_is_found() {
        use base64::Engine;
        let given = concat!("ya", "29.Example0_byC/x+y=z");
        // Raw, then lower-case percent-encoding, then JSON escapes.
        let mixed = concat!("ya", "29.Example0%5f%62%79%43\\/\\u0078\\u002By=z");
        assert_eq!(without_secrets(mixed, &[given]), HIDDEN);
        // Escapes whose start is escaped again: JSON in JSON, percent in JSON, HTML in HTML.
        for nested in [
            concat!("ya", "29.Example0_byC\\u005cu002fx+y=z"),
            concat!("ya", "29.Example0_byC%5Cu002fx+y=z"),
            concat!("ya", "29.Example0_byC&amp;#47;x+y=z"),
            concat!("ya", "29.Example0_byC\\u005cu005cu002fx+y=z"),
        ] {
            assert_eq!(without_secrets(nested, &[given]), HIDDEN, "{nested}");
        }
        for prefix in ["", "a", "ab"] {
            let encoded =
                base64::engine::general_purpose::STANDARD.encode(format!("{prefix}{given}!!"));
            let clean = without_secrets(&encoded, &[given]);
            assert!(clean.contains(HIDDEN), "{encoded} -> {clean}");
        }
    }
}
