//! The values an error or a record may hold besides fixed texts of this crate and numbers.
//!
//! The rule: no text of a server, of a machine, of the `ssh` program or of anything that
//! may hold a secret, a name, an address or a local folder becomes part of an error, of
//! the `Display` or `Debug` output of an error or a record, or of a phase of a run. Errors
//! and records are built from fixed texts and from values of closed, checked types only:
//! numbers, enums, and the [`PlainCode`] of this module.
//!
//! What a machine prints while it runs a command of the person is passed on apart from
//! that, as [`RemoteText`]: marked as text of a remote, bounded, with every character
//! that changes how other text shows written out, and never part of an error or a
//! record.

use std::{borrow::Cow, fmt};

/// A short code that came from outside and passed a strict check: 1 to
/// [`PlainCode::MAX_BYTES`] ASCII letters, digits, `.`, `_` or `-`, and not `.` or `..`.
///
/// Examples are a status or a reason of Google (`FAILED_PRECONDITION`), an error code
/// of the sign-in (`invalid_scope`), the code of the EasyLabs worker, the name of a
/// graphics card as Colab gives it (`T4`) and the name EasyLabs chose for a machine.
#[derive(Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct PlainCode(String);

impl PlainCode {
    /// The longest code, in bytes.
    pub const MAX_BYTES: usize = 64;

    /// The code, if `text` passes the check.
    pub fn new(text: &str) -> Option<Self> {
        let plain = !text.is_empty()
            && text.len() <= Self::MAX_BYTES
            && text != "."
            && text != ".."
            && text
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || b"._-".contains(&byte));
        plain.then(|| Self(text.to_owned()))
    }

    /// A code made from a name a remote gives with other characters too, such as the name
    /// of a graphics card that `nvidia-smi` prints (`Tesla T4` becomes `Tesla-T4`): each
    /// run of other characters becomes one `-`, and the code is cut to
    /// [`PlainCode::MAX_BYTES`]. `None` when no letter, digit, `.` or `_` is left.
    pub(crate) fn from_name(name: &str) -> Option<Self> {
        let mut code = String::new();
        for character in name.chars() {
            if code.len() >= Self::MAX_BYTES {
                break;
            }
            if character.is_ascii_alphanumeric() || matches!(character, '.' | '_') {
                code.push(character);
            } else if !code.is_empty() && !code.ends_with('-') {
                code.push('-');
            }
        }
        Self::new(code.trim_end_matches('-'))
    }

    /// [`PlainCode::from_name`], or the fixed code `fallback` of this crate when no plain
    /// character is left.
    pub(crate) fn from_name_or(name: &str, fallback: &'static str) -> Self {
        debug_assert!(Self::new(fallback).is_some(), "a fallback is a plain code");
        Self::from_name(name).unwrap_or_else(|| Self(fallback.to_owned()))
    }

    /// The code, if `text` passes the check and holds none of `secrets`, in any form
    /// the secret filter knows. For codes in answers that may repeat a secret.
    pub(crate) fn without_secrets(text: &str, secrets: &[&str]) -> Option<Self> {
        Self::new(text).filter(|_| crate::redact::without_secrets(text, secrets) == text)
    }

    /// The code.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl std::ops::Deref for PlainCode {
    type Target = str;

    fn deref(&self) -> &str {
        &self.0
    }
}

impl PartialEq<str> for PlainCode {
    fn eq(&self, other: &str) -> bool {
        self.0 == other
    }
}

impl PartialEq<&str> for PlainCode {
    fn eq(&self, other: &&str) -> bool {
        self.0 == *other
    }
}

impl fmt::Display for PlainCode {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl fmt::Debug for PlainCode {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "PlainCode({})", self.0)
    }
}

/// A plain code, or `none` for none.
pub(crate) struct OrNone<'a>(pub(crate) &'a Option<PlainCode>);

impl fmt::Display for OrNone<'_> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.0 {
            Some(code) => formatter.write_str(code.as_str()),
            None => formatter.write_str("none"),
        }
    }
}

/// The login methods a machine offered, as far as this crate knows them.
#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub struct AuthMethods {
    /// `publickey`.
    pub public_key: bool,
    /// `password`.
    pub password: bool,
    /// `keyboard-interactive`.
    pub keyboard_interactive: bool,
    /// `hostbased`.
    pub host_based: bool,
    /// `gssapi-with-mic` or `gssapi-keyex`.
    pub gssapi: bool,
    /// Any other method.
    pub other: bool,
}

impl AuthMethods {
    /// The methods of an SSH list such as `publickey,password`.
    pub(crate) fn from_list(list: &str) -> Self {
        let mut methods = Self::default();
        for method in list.split(',').map(str::trim).filter(|m| !m.is_empty()) {
            match method {
                "publickey" => methods.public_key = true,
                "password" => methods.password = true,
                "keyboard-interactive" => methods.keyboard_interactive = true,
                "hostbased" => methods.host_based = true,
                "gssapi-with-mic" | "gssapi-keyex" => methods.gssapi = true,
                _ => methods.other = true,
            }
        }
        methods
    }

    fn names(&self) -> Vec<&'static str> {
        [
            (self.public_key, "publickey"),
            (self.password, "password"),
            (self.keyboard_interactive, "keyboard-interactive"),
            (self.host_based, "hostbased"),
            (self.gssapi, "gssapi"),
            (self.other, "another method"),
        ]
        .into_iter()
        .filter_map(|(offered, name)| offered.then_some(name))
        .collect()
    }
}

impl fmt::Display for AuthMethods {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let names = self.names();
        if names.is_empty() {
            formatter.write_str("none named")
        } else {
            formatter.write_str(&names.join(", "))
        }
    }
}

impl fmt::Debug for AuthMethods {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "AuthMethods({self})")
    }
}

/// Text a machine or a server wrote, passed on apart from errors and records: the output
/// of a command, a note of a measurement. It is cut to [`RemoteText::MAX_BYTES`]. Its
/// [`RemoteText::shown`] form writes every control character (but the tab) and every
/// character that changes the direction or the lines of text as `\u{...}`.
///
/// The runtimes hide the secrets they know in it before it is passed on, in every form
/// the secret filter knows. That is a second line of defence and not a promise: a program
/// on the machine can print anything, in forms no filter knows. It never becomes part
/// of an error, of a record, or of the debug output of anything: its debug output is its
/// length.
#[derive(Clone, PartialEq, Eq)]
pub struct RemoteText(String);

impl RemoteText {
    /// The longest text, in bytes. Longer text is cut at a character boundary.
    pub const MAX_BYTES: usize = 64 * 1024;

    /// Text of a remote.
    pub fn new(text: impl Into<String>) -> Self {
        let mut text = text.into();
        if text.len() > Self::MAX_BYTES {
            let mut end = Self::MAX_BYTES;
            while !text.is_char_boundary(end) {
                end -= 1;
            }
            text.truncate(end);
        }
        Self(text)
    }

    /// The text to show: every control character but the tab, and every character that
    /// changes the direction or the lines of text, written as `\u{...}`.
    pub fn shown(&self) -> Cow<'_, str> {
        if !self.0.chars().any(needs_escape) {
            return Cow::Borrowed(&self.0);
        }
        let mut out = String::with_capacity(self.0.len() + 16);
        for character in self.0.chars() {
            if needs_escape(character) {
                out.push_str(&format!("\\u{{{:x}}}", u32::from(character)));
            } else {
                out.push(character);
            }
        }
        Cow::Owned(out)
    }

    /// The length in bytes.
    pub fn len(&self) -> usize {
        self.0.len()
    }

    /// Whether it is empty.
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// The text as it came: for a program that reads its own output (this crate reads the
    /// frames of the worker this way, each checked by its own rules). It is untrusted: it
    /// may hold anything a program on the machine printed. Never put it into an error, a
    /// record or a log line; show it through [`RemoteText::shown`].
    pub fn untrusted(&self) -> &str {
        &self.0
    }
}

fn needs_escape(character: char) -> bool {
    (character.is_control() && character != '\t')
        || crate::remote_text::changes_layout(character)
        || matches!(character, '\u{200b}'..='\u{200d}' | '\u{2060}' | '\u{feff}')
}

impl fmt::Debug for RemoteText {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "RemoteText({} bytes)", self.0.len())
    }
}

#[cfg(test)]
mod tests {
    use super::{AuthMethods, PlainCode, RemoteText};

    #[test]
    fn a_plain_code_is_short_plain_and_not_a_step_in_a_path() {
        for good in ["T4", "FAILED_PRECONDITION", "invalid_scope", "a.b-c", "x"] {
            assert_eq!(
                PlainCode::new(good).map(|c| c.to_string()),
                Some(good.into())
            );
        }
        for bad in [
            "",
            ".",
            "..",
            "a b",
            "a/b",
            "ä",
            "a\u{202e}",
            "a\n",
            &"x".repeat(65),
        ] {
            assert_eq!(PlainCode::new(bad), None, "{bad:?}");
        }
        assert!(PlainCode::new(&"x".repeat(64)).is_some());
        assert_eq!(
            PlainCode::without_secrets("s3cret-abcdefgh", &["s3cret-abcdefgh"]),
            None
        );
        assert!(PlainCode::without_secrets("invalid_grant", &["s3cret-abcdefgh"]).is_some());
    }

    #[test]
    fn a_name_of_a_remote_becomes_a_plain_code() {
        for (name, code) in [
            ("Tesla T4", Some("Tesla-T4")),
            ("  NVIDIA A100-SXM4-40GB  ", Some("NVIDIA-A100-SXM4-40GB")),
            ("\u{202e}L4\u{1b}[2J", Some("L4-2J")),
            ("a  /  b", Some("a-b")),
            ("..", None),
            ("", None),
            (" - ", None),
            ("ä ö", None),
        ] {
            assert_eq!(
                PlainCode::from_name(name).as_ref().map(PlainCode::as_str),
                code,
                "{name:?}"
            );
        }
        let long = PlainCode::from_name(&"GPU ".repeat(40)).expect("code");
        assert!(long.len() <= PlainCode::MAX_BYTES, "{long}");
        assert!(!long.ends_with('-'));
    }

    #[test]
    fn remote_text_is_cut_written_out_and_never_shown_in_a_debug_output() {
        let text = RemoteText::new("a\u{1b}[2Jb\u{202e}c\td\u{200b}e");
        assert_eq!(text.shown(), "a\\u{1b}[2Jb\\u{202e}c\td\\u{200b}e");
        assert_eq!(format!("{text:?}"), "RemoteText(16 bytes)");
        let long = RemoteText::new("ä".repeat(RemoteText::MAX_BYTES));
        assert!(long.len() <= RemoteText::MAX_BYTES);
        assert!(long.untrusted().chars().all(|c| c == 'ä'));
    }

    #[test]
    fn login_methods_are_a_closed_list() {
        let methods = AuthMethods::from_list("publickey,password,anna@lab");
        assert!(methods.public_key && methods.password && methods.other);
        assert_eq!(methods.to_string(), "publickey, password, another method");
        assert_eq!(AuthMethods::from_list("").to_string(), "none named");
    }
}
