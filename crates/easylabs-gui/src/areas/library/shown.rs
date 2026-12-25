//! Text from a catalog, shown so that nothing in it can hide or pretend.
//!
//! Names, purposes, licences and addresses of a catalog come from a source that is not
//! trusted. Characters that a reader cannot see (control characters, marks that change
//! the direction of writing, zero-width characters) are shown as their code point, such
//! as `[U+202E]`, so that a name cannot run backwards or hide a part. An address is
//! shown in full, and its real host is named on its own: in
//! `https://trusted.example@other.example/` the host is `other.example`.

/// Whether `character` changes what a reader sees without being seen itself.
fn is_hidden(character: char) -> bool {
    character.is_control()
        || matches!(
            character,
            // Marks and overrides of the writing direction.
            '\u{061C}' | '\u{200E}' | '\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}'
            // Zero-width characters, the word joiner and the byte order mark.
            | '\u{200B}'..='\u{200D}' | '\u{2060}'..='\u{2064}' | '\u{FEFF}'
            // A soft hyphen, the Mongolian vowel separator and the Hangul fillers.
            | '\u{00AD}' | '\u{180E}' | '\u{115F}' | '\u{1160}' | '\u{3164}' | '\u{FFA0}'
            // Tag characters, which can spell text that is never drawn.
            | '\u{E0000}'..='\u{E007F}'
            // Variation selectors.
            | '\u{FE00}'..='\u{FE0F}'
            // Characters for interlinear notes and object replacement.
            | '\u{FFF9}'..='\u{FFFC}'
        )
}

/// `text` with every hidden character written as its code point, `[U+202E]`. Line
/// breaks are kept if `keep_lines` is set (for longer texts such as a licence), else they
/// are written out too.
pub(crate) fn visible(text: &str, keep_lines: bool) -> String {
    let mut shown = String::with_capacity(text.len());
    for character in text.chars() {
        if keep_lines && character == '\n' {
            shown.push('\n');
        } else if is_hidden(character) {
            shown.push_str(&format!("[U+{:04X}]", u32::from(character)));
        } else {
            shown.push(character);
        }
    }
    shown
}

/// Whether `text` holds a character that [`visible`] writes out.
pub(crate) fn has_hidden(text: &str) -> bool {
    text.chars().any(is_hidden)
}

/// An address from a catalog, taken apart only as far as needed to show it honestly.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Address {
    /// The scheme in lower case, such as `https`; empty if there is none.
    pub(crate) scheme: String,
    /// The host, as written; empty if there is none.
    pub(crate) host: String,
    /// Whether the address names a user before the host (`user@host`), which can make a
    /// different host look like the real one.
    pub(crate) has_user: bool,
}

impl Address {
    /// Takes `text` apart: `scheme://[user@]host[:port][/…]`. Text without `://` has no
    /// scheme and no host.
    pub(crate) fn parse(text: &str) -> Self {
        let Some((scheme, rest)) = text.split_once("://") else {
            return Self {
                scheme: String::new(),
                host: String::new(),
                has_user: false,
            };
        };
        let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
        let (has_user, host_and_port) = match authority.rsplit_once('@') {
            Some((_, after)) => (true, after),
            None => (false, authority),
        };
        let host = if let Some(bracketed) = host_and_port.strip_prefix('[') {
            // An IPv6 address: `[::1]:8080`.
            bracketed.split(']').next().unwrap_or_default()
        } else {
            host_and_port.split(':').next().unwrap_or_default()
        };
        Self {
            scheme: scheme.to_ascii_lowercase(),
            host: host.to_owned(),
            has_user,
        }
    }

    /// Whether the address may be handed to the opener of the window: a web address
    /// (`http` or `https`) with a host, without hidden characters or spaces.
    pub(crate) fn may_open(text: &str) -> bool {
        let address = Self::parse(text);
        matches!(address.scheme.as_str(), "http" | "https")
            && !address.host.is_empty()
            && !has_hidden(text)
            && !text.chars().any(char::is_whitespace)
    }

    /// Whether the host holds characters outside ASCII, which can imitate the letters of
    /// another host.
    pub(crate) fn host_is_not_ascii(&self) -> bool {
        !self.host.is_ascii()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hidden_characters_are_written_as_their_code_point() {
        assert_eq!(visible("abc\u{202E}gpj.exe", false), "abc[U+202E]gpj.exe");
        assert_eq!(visible("a\u{200B}b", false), "a[U+200B]b");
        assert_eq!(visible("a\nb\tc", false), "a[U+000A]b[U+0009]c");
        assert_eq!(visible("a\nb\tc", true), "a\nb[U+0009]c");
        assert_eq!(visible("Größe – fine", false), "Größe – fine");
        assert!(has_hidden("x\u{2066}y"));
        assert!(!has_hidden("plain text"));
    }

    #[test]
    fn the_real_host_of_an_address_is_found() {
        let address = Address::parse("https://trusted.example@other.example/file");
        assert_eq!(address.host, "other.example");
        assert!(address.has_user);
        let plain = Address::parse("HTTPS://models.example.org:8443/a?b#c");
        assert_eq!(plain.scheme, "https");
        assert_eq!(plain.host, "models.example.org");
        assert!(!plain.has_user);
        assert_eq!(Address::parse("https://[::1]:80/x").host, "::1");
        assert_eq!(Address::parse("MIT").host, "");
        assert!(!Address::parse("https://xn--e1afmkfd.example").host_is_not_ascii());
        assert!(Address::parse("https://ex\u{430}mple.invalid").host_is_not_ascii());
    }

    #[test]
    fn only_plain_web_addresses_may_be_opened() {
        assert!(Address::may_open("https://example.org/x"));
        assert!(Address::may_open("http://example.org"));
        assert!(!Address::may_open("javascript://example.org/alert"));
        assert!(!Address::may_open("file:///C:/Windows"));
        assert!(!Address::may_open("https://"));
        assert!(!Address::may_open("https://example.org/\u{202E}x"));
        assert!(!Address::may_open("https://example.org/a b"));
        assert!(!Address::may_open("Apache-2.0"));
    }
}
