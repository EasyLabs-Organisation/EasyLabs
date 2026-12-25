//! Every way a server or a machine could write a secret back, and every way to read a text
//! back, written here on their own, independently of the crate: the tests encode with
//! these, let the crate filter, and decode what came out with these again.

use base64::Engine;

fn hex_escape(byte: u8, upper: bool, prefix: &str) -> String {
    if upper {
        format!("{prefix}{byte:02X}")
    } else {
        format!("{prefix}{byte:02x}")
    }
}

fn unreserved(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~')
}

/// Percent-encoding of every byte (`all`) or of the reserved ones only, with upper- or
/// lower-case hex digits, or with the case changing from escape to escape (`mixed`).
fn percent(text: &str, all: bool, upper: bool, mixed: bool) -> String {
    let mut out = String::new();
    for (index, byte) in text.bytes().enumerate() {
        if all || !unreserved(byte) {
            let upper = if mixed { index % 2 == 0 } else { upper };
            out.push_str(&hex_escape(byte, upper, "%"));
        } else {
            out.push(char::from(byte));
        }
    }
    out
}

/// JSON escapes: `\/` for `/` only, or `\u00XX` for every character (or only the
/// reserved ones).
fn json_escaped(text: &str, all: bool, upper: bool) -> String {
    let mut out = String::new();
    for character in text.chars() {
        let reserved = !character.is_ascii_alphanumeric();
        if all || reserved {
            let mut units = [0u16; 2];
            for unit in character.encode_utf16(&mut units) {
                if upper {
                    out.push_str(&format!("\\u{unit:04X}"));
                } else {
                    out.push_str(&format!("\\u{unit:04x}"));
                }
            }
        } else {
            out.push(character);
        }
    }
    out
}

fn html_references(text: &str, hex: bool) -> String {
    text.chars()
        .map(|character| {
            if hex {
                format!("&#x{:x};", u32::from(character))
            } else {
                format!("&#{};", u32::from(character))
            }
        })
        .collect()
}

/// The forms of `secret` a server could write back.
pub fn variants(secret: &str) -> Vec<String> {
    let half = secret.len() / 2;
    let half = (half..=secret.len())
        .find(|index| secret.is_char_boundary(*index))
        .unwrap_or(secret.len());
    let (head, tail) = secret.split_at(half);
    let mut forms = vec![
        secret.to_owned(),
        secret.to_ascii_uppercase(),
        secret.to_ascii_lowercase(),
        percent(secret, true, true, false),
        percent(secret, true, false, false),
        percent(secret, true, false, true),
        percent(secret, false, true, false),
        percent(secret, false, false, false),
        percent(&percent(secret, false, true, false), false, true, false),
        percent(&percent(secret, true, false, false), false, false, false),
        secret.replace('/', "\\/"),
        secret.replace('/', "\\\\/"),
        json_escaped(secret, true, false),
        json_escaped(secret, true, true),
        json_escaped(secret, false, false),
        json_escaped(&json_escaped(secret, false, false), false, false),
        html_references(secret, true),
        html_references(secret, false),
        base64::engine::general_purpose::STANDARD.encode(secret),
        base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(secret),
        secret.replace(' ', "+"),
        // The two halves in different forms.
        format!("{head}{}", percent(tail, true, false, false)),
        format!(
            "{}{}",
            json_escaped(head, true, false),
            percent(tail, false, false, true)
        ),
        format!(
            "{}{}",
            percent(head, true, true, false),
            tail.replace('/', "\\/")
        ),
    ];
    forms.sort();
    forms.dedup();
    forms
}

/// Percent decoding as in a form (`+` is a space).
fn form_decoded(text: &str) -> String {
    percent_decoded_with(text, true)
}

/// Percent decoding as in a path (`+` stays).
fn percent_decoded(text: &str) -> String {
    percent_decoded_with(text, false)
}

fn percent_decoded_with(text: &str, plus_is_space: bool) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        let pair = bytes
            .get(index + 1..index + 3)
            .and_then(|pair| std::str::from_utf8(pair).ok())
            .and_then(|pair| u8::from_str_radix(pair, 16).ok());
        match (bytes[index], pair) {
            (b'%', Some(byte)) => {
                out.push(byte);
                index += 3;
            }
            (b'+', _) if plus_is_space => {
                out.push(b' ');
                index += 1;
            }
            (byte, _) => {
                out.push(byte);
                index += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn json_unescaped(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::new();
    let mut index = 0;
    while index < chars.len() {
        if chars[index] != '\\' {
            out.push(chars[index]);
            index += 1;
            continue;
        }
        let mut next = index;
        while chars.get(next) == Some(&'\\') {
            next += 1;
        }
        match chars.get(next) {
            Some('u') => {
                let code: String = chars.iter().skip(next + 1).take(4).collect();
                match u32::from_str_radix(&code, 16).ok().and_then(char::from_u32) {
                    Some(character) if code.len() == 4 => {
                        out.push(character);
                        index = next + 5;
                    }
                    _ => {
                        out.push('\\');
                        index += 1;
                    }
                }
            }
            Some(escaped @ ('/' | '"' | '\'')) => {
                out.push(*escaped);
                index = next + 1;
            }
            _ => {
                out.push('\\');
                index += 1;
            }
        }
    }
    out
}

fn html_decoded(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(start) = rest.find("&#") {
        out.push_str(&rest[..start]);
        let after = &rest[start + 2..];
        let end = after.find(';');
        let decoded = end.and_then(|end| {
            let body = &after[..end];
            let value = match body.strip_prefix(['x', 'X']) {
                Some(hex) => u32::from_str_radix(hex, 16).ok(),
                None => body.parse().ok(),
            };
            value
                .and_then(char::from_u32)
                .map(|character| (character, end))
        });
        match decoded {
            Some((character, end)) => {
                out.push(character);
                rest = &after[end + 1..];
            }
            None => {
                out.push_str("&#");
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

/// The texts every run of base64 letters (8 or more) in `text` decodes to.
fn base64_runs(text: &str) -> Vec<String> {
    let is_letter = |c: char| c.is_ascii_alphanumeric() || matches!(c, '+' | '/' | '-' | '_' | '=');
    text.split(|c: char| !is_letter(c))
        .filter(|run| run.len() >= 8)
        .flat_map(|run| {
            let trimmed = run.trim_end_matches('=');
            let mut found = Vec::new();
            for start in 0..4.min(trimmed.len()) {
                let piece = &trimmed[start..];
                for engine in [
                    base64::engine::general_purpose::STANDARD_NO_PAD,
                    base64::engine::general_purpose::URL_SAFE_NO_PAD,
                ] {
                    for end in [
                        piece.len(),
                        piece.len().saturating_sub(1),
                        piece.len().saturating_sub(2),
                    ] {
                        if let Ok(bytes) = engine.decode(&piece[..end]) {
                            found.push(String::from_utf8_lossy(&bytes).into_owned());
                        }
                    }
                }
            }
            found
        })
        .collect()
}

/// `text` and everything it reads as after up to three rounds of percent (path or form),
/// JSON and HTML decoding, and the base64 runs of each.
pub fn decoded_views(text: &str) -> Vec<String> {
    let decoders: [fn(&str) -> String; 4] =
        [percent_decoded, form_decoded, json_unescaped, html_decoded];
    let mut views = vec![text.to_owned()];
    let mut frontier = vec![text.to_owned()];
    for _ in 0..3 {
        let mut next = Vec::new();
        for view in &frontier {
            for decode in decoders {
                let decoded = decode(view);
                if !views.contains(&decoded) {
                    views.push(decoded.clone());
                    next.push(decoded);
                }
            }
        }
        frontier = next;
    }
    let runs: Vec<String> = views.iter().flat_map(|view| base64_runs(view)).collect();
    views.extend(runs);
    views
}

/// Whether `text`, read in any of the ways above, holds `secret` (ignoring the case of
/// ASCII letters).
pub fn shows(text: &str, secret: &str) -> bool {
    let wanted = secret.to_ascii_lowercase();
    decoded_views(text)
        .iter()
        .any(|view| view.to_ascii_lowercase().contains(&wanted))
}
