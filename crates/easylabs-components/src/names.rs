//! The rules for every name from a catalog that becomes part of a path on disk.
//!
//! Entry ids and versions become folder names, file paths are joined below the folder of an
//! entry. All of them come from a catalog that is not trusted, so the rules are strict and
//! the same on every system: what is valid on Linux is also valid on Windows. The rules for
//! file paths and the names of Windows devices are those of `easylabs-ir`; its strict tier
//! ([`easylabs_ir::check_portable_path`]) is the one for names a program gives itself.

use easylabs_ir::is_device_name;
use std::fmt;

/// Why a relative file path from a catalog or a receipt was refused: a fault of the strict
/// path rules of `easylabs-ir`.
pub use easylabs_ir::PortablePathFault as PathFault;

/// Why an entry id or a version was refused.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, thiserror::Error)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum NameFault {
    /// The name is empty.
    #[error("it is empty")]
    Empty,
    /// The name is longer than the limit.
    #[error("it is {found} bytes long, the limit is {maximum}")]
    TooLong {
        /// Length in bytes.
        found: usize,
        /// The largest accepted length in bytes.
        maximum: usize,
    },
    /// The first character is not allowed there.
    #[error("it starts with {character:?}")]
    InvalidStart {
        /// The refused first character.
        character: char,
    },
    /// A later character is not allowed.
    #[error("it contains {character:?}")]
    InvalidCharacter {
        /// The first refused character.
        character: char,
    },
    /// The name has an empty part between dots, or ends in a dot.
    #[error("it has an empty part between dots or ends in a dot")]
    EmptyPart,
    /// The part before the first dot is a name Windows reserves for a device.
    #[error("\"{part}\" is the name of a Windows device")]
    ReservedName {
        /// The refused part.
        part: String,
    },
}

/// Checks a name made of parts separated by dots, each part made of characters `allowed`.
fn check_dotted(
    name: &str,
    max_bytes: usize,
    start: fn(char) -> bool,
    allowed: fn(char) -> bool,
) -> Result<(), NameFault> {
    if name.len() > max_bytes {
        return Err(NameFault::TooLong {
            found: name.len(),
            maximum: max_bytes,
        });
    }
    let mut characters = name.chars();
    match characters.next() {
        None => return Err(NameFault::Empty),
        Some(first) if start(first) => {}
        Some(character) => return Err(NameFault::InvalidStart { character }),
    }
    if let Some(character) = characters.find(|character| *character != '.' && !allowed(*character))
    {
        return Err(NameFault::InvalidCharacter { character });
    }
    if name.split('.').any(str::is_empty) {
        return Err(NameFault::EmptyPart);
    }
    let first = name.split('.').next().unwrap_or(name);
    if is_device_name(first) {
        return Err(NameFault::ReservedName {
            part: first.to_owned(),
        });
    }
    Ok(())
}

/// Checks the id of a catalog entry, which is also the name of its folder.
///
/// An id is made of lower-case ASCII letters, digits, `-` and `.`, starts with a letter, has
/// no empty part between dots, and does not start with a Windows device name. Lower case
/// only, so that two ids never name the same folder on a system that ignores case.
pub fn check_entry_id(id: &str, max_bytes: usize) -> Result<(), NameFault> {
    check_dotted(
        id,
        max_bytes,
        |character| character.is_ascii_lowercase(),
        |character| {
            character.is_ascii_lowercase() || character.is_ascii_digit() || character == '-'
        },
    )
}

/// Checks the version of a catalog entry, which a source may use as a folder name.
///
/// A version is made of ASCII letters, digits, `-`, `_`, `+` and `.`, starts with a letter or
/// a digit, has no empty part between dots and is not a Windows device name, for example
/// `1.2.0` or `0.1.0-dev.0+build_7`.
pub fn check_version(version: &str, max_bytes: usize) -> Result<(), NameFault> {
    check_dotted(
        version,
        max_bytes,
        |character| character.is_ascii_alphanumeric(),
        |character| character.is_ascii_alphanumeric() || matches!(character, '-' | '_' | '+'),
    )
}

/// Checks a path below the folder of an entry, written with `/`, with the strict path rules
/// of `easylabs-ir` ([`easylabs_ir::check_portable_path`]).
///
/// The path is not empty, not absolute, names no drive, network share or data stream, and
/// has no empty, `.` or `..` part. No part ends in a dot or a space or is a Windows device
/// name, and only ASCII letters, digits, `-`, `_`, `.` and `+` occur. So a path never leaves
/// the folder it is joined to, and means the same file on every system.
///
/// Two paths that differ only in case are the same file on Windows and macOS; the catalog
/// check refuses such pairs (see [`path_key`]).
pub fn check_relative_path(path: &str, max_bytes: usize) -> Result<(), PathFault> {
    easylabs_ir::check_portable_path(path, max_bytes)
}

/// The form of a checked path under which two paths are the same file on every system: in
/// lower case. Valid paths are ASCII, so this is exact.
pub(crate) fn path_key(path: &str) -> String {
    path.to_ascii_lowercase()
}

/// A text for messages that lists names in quotes: `"a", "b"`.
pub(crate) struct Quoted<'a>(pub(crate) &'a [String]);

impl fmt::Display for Quoted<'_> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (index, name) in self.0.iter().enumerate() {
            if index > 0 {
                formatter.write_str(", ")?;
            }
            write!(formatter, "\"{name}\"")?;
        }
        Ok(())
    }
}
