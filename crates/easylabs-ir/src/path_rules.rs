//! The rules a path inside a project folder follows as text, and the rules for a name that
//! becomes part of a file name.
//!
//! The rules are the same on every system, so that a project folder means the same files on
//! Windows, Linux and macOS. There are two tiers: a path a person writes may hold spaces and
//! letters outside ASCII ([`check_relative_path`](crate::check_relative_path)); a path a
//! program names itself, such as the file of a component or of a dataset it writes, is held
//! to a small set of characters ([`check_portable_path`]).

use crate::is_short_name;
use serde::Serialize;

/// File names Windows reserves for devices, whatever their extension. Windows counts the
/// superscript digits `¹`, `²` and `³` as digits of `COM` and `LPT`. `CLOCK$` is the clock
/// device of earlier versions of Windows and stays refused.
const DEVICE_NAMES: [&str; 33] = [
    "con", "conin$", "conout$", "prn", "aux", "nul", "clock$", "com0", "com1", "com2", "com3",
    "com4", "com5", "com6", "com7", "com8", "com9", "com¹", "com²", "com³", "lpt0", "lpt1", "lpt2",
    "lpt3", "lpt4", "lpt5", "lpt6", "lpt7", "lpt8", "lpt9", "lpt¹", "lpt²", "lpt³",
];

/// Characters Windows does not allow in a file name, beside `\`, `/`, `:` and control
/// characters.
const FORBIDDEN_CHARACTERS: [char; 6] = ['<', '>', '"', '|', '?', '*'];

/// The part of `name` Windows compares with the names of its devices: the part before the
/// first dot, without the spaces at its end.
fn device_stem(name: &str) -> &str {
    name.split('.').next().unwrap_or(name).trim_end_matches(' ')
}

/// Whether `name`, a file or folder name, is the name of a Windows device as Windows reads
/// it: the part before the first dot, without the spaces at its end, in any case. `CON`,
/// `nul.txt`, `Aux .json`, `COM0`, `LPT¹` and `clock$` are; `console` and `a.nul` are not.
///
/// Such a name means the device, not a file, in every folder on Windows.
pub fn is_device_name(name: &str) -> bool {
    let stem = device_stem(name);
    DEVICE_NAMES
        .iter()
        .any(|device| device.eq_ignore_ascii_case(stem))
}

/// Why a path was refused by [`check_portable_path`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, thiserror::Error)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum PortablePathFault {
    /// The path is empty.
    #[error("it is empty")]
    Empty,
    /// The path is longer than the limit.
    #[error("it is {found} bytes long, the limit is {maximum}")]
    TooLong {
        /// Length in bytes.
        found: usize,
        /// The largest accepted length in bytes.
        maximum: usize,
    },
    /// The path starts with `/`: it is absolute, or a network path written `//server/share`.
    #[error("it is absolute; a path has to stay inside its folder")]
    Absolute,
    /// The path contains `\`, which Windows reads as a separator, also in `C:\` and
    /// `\\server\share`.
    #[error("it contains '\\'; paths are written with '/'")]
    Backslash,
    /// The path contains `:`, which names a drive (`C:`) or an alternate data stream
    /// (`file:stream`) on Windows.
    #[error("it contains ':', which names a drive or a data stream on Windows")]
    Colon,
    /// The path has an empty part, as in `a//b` or `a/`.
    #[error("it has an empty part")]
    EmptyPart,
    /// The path has a `.` or `..` part.
    #[error("it has a '.' or '..' part; a path has to stay inside its folder")]
    DotPart,
    /// A part ends in a dot or a space, which Windows drops, so that two names would be
    /// one file.
    #[error("the part \"{part}\" ends in a dot or a space")]
    TrailingDotOrSpace {
        /// The refused part.
        part: String,
    },
    /// A part is a name Windows reserves for a device, whatever its case and extension.
    #[error("the part \"{part}\" is the name of a Windows device")]
    ReservedName {
        /// The refused part.
        part: String,
    },
    /// A character outside ASCII letters, digits, `-`, `_`, `.` and `+`.
    #[error("it contains {character:?}; allowed are ASCII letters, digits, '-', '_', '.' and '+'")]
    InvalidCharacter {
        /// The first refused character.
        character: char,
    },
}

/// Whether `character` may stand in a path a program names itself.
fn is_portable(character: char) -> bool {
    character.is_ascii_alphanumeric() || matches!(character, '-' | '_' | '.' | '+')
}

/// Checks `path`, a path a program names itself below a folder, written with `/`, of at
/// most `max_bytes` bytes.
///
/// This is the strict tier of the path rules, for names no person types: the files of a
/// component, the files of a dataset a program writes. On top of the rules of
/// [`check_relative_path`](crate::check_relative_path) (not absolute, no drive, network
/// share or data stream, no empty, `.` or `..` part, no part that ends in a dot or a space
/// or is the name of a Windows device), only ASCII letters, digits, `-`, `_`, `.` and `+`
/// occur. So the path never leaves the folder it is joined to, needs no quoting and means
/// the same file on every system; two paths that differ only in case are still one file on
/// Windows and macOS, which the caller compares.
///
/// The faults are checked in this order: emptiness, length, a leading `/`, `\`, `:`, and
/// then part by part an empty part, a `.` or `..` part, a dot or space at the end, a device
/// name and a character outside the set. A device name with a superscript digit (`COM¹`)
/// holds a character outside the set and is refused for that character.
pub fn check_portable_path(path: &str, max_bytes: usize) -> Result<(), PortablePathFault> {
    if path.is_empty() {
        return Err(PortablePathFault::Empty);
    }
    if path.len() > max_bytes {
        return Err(PortablePathFault::TooLong {
            found: path.len(),
            maximum: max_bytes,
        });
    }
    if path.starts_with('/') {
        return Err(PortablePathFault::Absolute);
    }
    if path.contains('\\') {
        return Err(PortablePathFault::Backslash);
    }
    if path.contains(':') {
        return Err(PortablePathFault::Colon);
    }
    for part in path.split('/') {
        if part.is_empty() {
            return Err(PortablePathFault::EmptyPart);
        }
        if part == "." || part == ".." {
            return Err(PortablePathFault::DotPart);
        }
        if part.ends_with(['.', ' ']) {
            return Err(PortablePathFault::TrailingDotOrSpace {
                part: part.to_owned(),
            });
        }
        if device_stem(part).is_ascii() && is_device_name(part) {
            return Err(PortablePathFault::ReservedName {
                part: part.to_owned(),
            });
        }
        if let Some(character) = part.chars().find(|character| !is_portable(*character)) {
            return Err(PortablePathFault::InvalidCharacter { character });
        }
    }
    Ok(())
}

/// Why `part`, one part of a path between two `/`, is refused, if it is.
pub(crate) fn part_fault(part: &str) -> Option<&'static str> {
    if part.is_empty() {
        Some("it is absolute or has an empty part")
    } else if part == "." || part == ".." {
        Some("it has a '.' or '..' part; the path has to stay inside the project folder")
    } else if part.ends_with(['.', ' ']) {
        Some("a part ends in a dot or a space")
    } else if is_device_name(part) {
        Some("a part is the name of a Windows device")
    } else if is_short_name(part) {
        Some(
            "a part has the form of a short 8.3 name (as PROGRA~1), which can name another file \
             on Windows",
        )
    } else {
        None
    }
}

/// Why `path` is refused as the path of a file inside a folder, if it is.
///
/// The path is written with `/`, is not absolute, names no drive, share or stream, and has
/// no empty, `.` or `..` part. No part ends in a dot or a space, holds a character Windows
/// does not allow, is the name of a Windows device or has the form of a short 8.3 name.
/// Emptiness, length and control characters are the caller's to check.
pub(crate) fn path_fault(path: &str) -> Option<&'static str> {
    if path.contains(['\\', ':']) {
        return Some("it contains '\\' or ':'; write a path inside the project folder with '/'");
    }
    if path.contains(FORBIDDEN_CHARACTERS) {
        return Some("it contains a character Windows does not allow in a file name");
    }
    path.split('/').find_map(part_fault)
}

#[cfg(test)]
mod tests {
    use super::{is_device_name, path_fault};

    #[test]
    fn device_names_are_found_in_every_spelling() {
        for name in [
            "CON",
            "nul",
            "Aux.json",
            "com0",
            "LPT0.txt",
            "COM¹",
            "lpt³.bin",
            "nul .json",
            "NUL  ",
            "conin$",
            "CLOCK$.txt",
        ] {
            assert!(is_device_name(name), "{name:?}");
        }
        for name in ["console", "nullable", "com10", "lpt", "a.nul", "_con"] {
            assert!(!is_device_name(name), "{name:?}");
        }
    }

    #[test]
    fn paths_that_leave_the_folder_or_mean_something_else_on_windows_are_refused() {
        for path in [
            "../x",
            "a/../b",
            "/abs",
            "C:/x",
            "a\\b",
            "file.txt:stream",
            "a//b",
            "a/./b",
            "a.",
            "a /b",
            "data/nul .json",
            "data/COM0",
            "x?y",
            "x*",
            "a<b",
            "a|b",
            "\"q\"",
        ] {
            assert!(path_fault(path).is_some(), "{path:?}");
        }
        for path in ["data/train.txt", "a/b/c.json", ".hidden", "a b/c d.txt"] {
            assert_eq!(path_fault(path), None, "{path:?}");
        }
    }
}
