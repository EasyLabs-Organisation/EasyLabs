//! What a release says about its package: a small text file beside it, signed by the owner of
//! the project.
//!
//! ```text
//! signature <128 hex digits>
//! EasyLabs update 1
//! version 0.1.0-alpha.3
//! system windows-x86_64
//! bytes 31234567
//! sha256 <64 hex digits>
//!
//! <what changed>
//! ```
//!
//! The signature stands for every byte after its line. It is checked before anything else is
//! read, and nothing of a text without a valid one is used or shown. The lines have this
//! order and no others stand between them.

use crate::{
    MAX_NOTES_CHARS, MAX_NOTES_LINES, Signatures, System, Version, clean_block, keys::from_hex,
};
use std::cmp::Ordering;

/// The largest file that is read, in bytes.
pub const MAX_STATEMENT_BYTES: usize = 64 * 1024;

/// The first signed line: the kind of the text and the form it is written in.
const FORM: &str = "EasyLabs update 1";

/// What a release says about its package.
///
/// Only [`Statement::read`] makes one, once the signature is checked. So whoever holds one holds
/// a text of ours, and nothing else can start the load of a package.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct Statement {
    /// The version of the release.
    pub version: Version,
    /// The system the package is for, by its name ([`System::name`]).
    pub system: String,
    /// The size of the package in bytes.
    pub bytes: u64,
    /// The SHA-256 checksum of the package as 64 lower-case hex digits.
    pub sha256: String,
    /// What changed, as plain text: cleaned, shortened, never interpreted.
    pub changes: String,
    /// Whether the changes were shortened.
    pub changes_cut: bool,
}

/// Why a file says nothing EasyLabs can go by.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum StatementFault {
    /// None of our keys signed it: it may come from anybody.
    #[error("it carries no valid signature of ours")]
    NotSigned,
    /// It is ours, but written in a form this version does not know.
    #[error("it is ours, but in a form this version does not know")]
    OtherForm,
    /// It is ours, but speaks of another version than the one asked for.
    #[error("it is ours, but for another version")]
    OtherVersion,
    /// It is ours, but for another system.
    #[error("it is ours, but for another system")]
    OtherSystem,
    /// It is ours, but its version is not newer than this program.
    #[error("it is ours, but not newer than this version")]
    NotNewer,
}

impl Statement {
    /// Reads `file` if `signatures` says that it is ours.
    ///
    /// # Errors
    ///
    /// [`StatementFault::NotSigned`] for everything that is not, whatever else is wrong with
    /// it, and [`StatementFault::OtherForm`] for a text of ours this version cannot read.
    pub fn read(file: &[u8], signatures: &dyn Signatures) -> Result<Self, StatementFault> {
        let signed = signed_text(file, signatures).ok_or(StatementFault::NotSigned)?;
        parse(signed).ok_or(StatementFault::OtherForm)
    }

    /// Whether this is the release `asked` for `system`, and newer than `current`.
    ///
    /// The name of a file and the list of releases are not signed. An old release that was
    /// given a new name still says here which version it is.
    ///
    /// # Errors
    ///
    /// Says which of the three does not hold.
    pub fn fits(
        &self,
        asked: &Version,
        current: &Version,
        system: &System,
    ) -> Result<(), StatementFault> {
        if self.system != system.name() {
            Err(StatementFault::OtherSystem)
        } else if self.version != *asked {
            Err(StatementFault::OtherVersion)
        } else if self.version.precedence(current) != Ordering::Greater {
            Err(StatementFault::NotNewer)
        } else {
            Ok(())
        }
    }
}

/// The bytes after the line with the signature, if that signature is ours for them.
fn signed_text<'a>(file: &'a [u8], signatures: &dyn Signatures) -> Option<&'a [u8]> {
    if file.len() > MAX_STATEMENT_BYTES {
        return None;
    }
    let end = file.iter().position(|byte| *byte == b'\n')?;
    let (line, rest) = file.split_at(end);
    let text = rest.get(1..)?;
    let digits = std::str::from_utf8(line).ok()?.strip_prefix("signature ")?;
    let signature = from_hex(digits)?;
    signatures.are_ours(text, &signature).then_some(text)
}

/// Reads the signed text.
fn parse(text: &[u8]) -> Option<Statement> {
    let text = std::str::from_utf8(text).ok()?;
    let mut rest = text;
    let mut line = || {
        let (line, after) = rest.split_once('\n')?;
        rest = after;
        Some(line)
    };
    if line()? != FORM {
        return None;
    }
    let version = Version::parse(line()?.strip_prefix("version ")?).ok()?;
    let system = line()?.strip_prefix("system ")?.to_owned();
    let bytes = number(line()?.strip_prefix("bytes ")?)?;
    let sha256 = line()?.strip_prefix("sha256 ")?.to_owned();
    if !line()?.is_empty() {
        return None;
    }
    let plain =
        |byte: u8| byte.is_ascii_lowercase() || byte.is_ascii_digit() || b"_-".contains(&byte);
    if system.is_empty() || !system.bytes().all(plain) || from_hex::<32>(&sha256).is_none() {
        return None;
    }
    let changes = clean_block(rest, MAX_NOTES_CHARS, MAX_NOTES_LINES);
    Some(Statement {
        version,
        system,
        bytes,
        sha256,
        changes: changes.text,
        changes_cut: changes.cut,
    })
}

/// A size above 0, written with digits alone and without a zero in front.
fn number(text: &str) -> Option<u64> {
    let digits = !text.starts_with('0') && text.bytes().all(|byte| byte.is_ascii_digit());
    digits.then(|| text.parse().ok()).flatten()
}
