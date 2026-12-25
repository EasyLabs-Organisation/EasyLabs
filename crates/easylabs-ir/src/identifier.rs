//! Identifiers of nodes and blocks, and the one rule every name in a graph follows.

use crate::path_rules::is_device_name;
use serde::{Deserialize, Serialize};
use std::fmt;

/// Why a name is not an identifier.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum IdentifierFault {
    /// The name has no characters.
    #[error("it is empty")]
    Empty,
    /// The name is longer than the limit allows.
    #[error("it is {found} bytes long, the limit is {maximum}")]
    TooLong {
        /// Length of the name in bytes.
        found: usize,
        /// The largest accepted length in bytes.
        maximum: usize,
    },
    /// The first character is not an ASCII letter or an underscore.
    #[error("it starts with {character:?}, not with an ASCII letter or '_'")]
    InvalidStart {
        /// The refused first character.
        character: char,
    },
    /// A later character is not an ASCII letter, a digit, `_`, `-` or `.`.
    #[error("it contains {character:?}; allowed are ASCII letters, digits, '_', '-' and '.'")]
    InvalidCharacter {
        /// The first refused character.
        character: char,
    },
    /// The name is, or begins with, the name of a Windows device, such as `CON` or
    /// `nul.txt`. Only names that become file names are held to this rule.
    #[error("it is the name of a Windows device")]
    DeviceName,
    /// The name ends in a dot, which Windows drops from a file name. Only names that become
    /// file names are held to this rule.
    #[error("it ends in a dot")]
    EndsWithDot,
}

/// Checks that `name` starts with an ASCII letter or `_` and continues with ASCII letters,
/// digits, `_`, `-` or `.`. The length is checked by [`check_identifier`].
pub(crate) fn check_characters(name: &str) -> Result<(), IdentifierFault> {
    let mut characters = name.chars();
    match characters.next() {
        None => return Err(IdentifierFault::Empty),
        Some(first) if first.is_ascii_alphabetic() || first == '_' => {}
        Some(character) => return Err(IdentifierFault::InvalidStart { character }),
    }
    let allowed =
        |character: char| character.is_ascii_alphanumeric() || matches!(character, '_' | '-' | '.');
    match characters.find(|character| !allowed(*character)) {
        Some(character) => Err(IdentifierFault::InvalidCharacter { character }),
        None => Ok(()),
    }
}

/// Checks that `name` is an identifier of at most `max_bytes` bytes.
///
/// An identifier starts with an ASCII letter or `_` and continues with ASCII letters, digits,
/// `_`, `-` or `.`. Node ids, block ids, port names and parameter names all follow this rule,
/// so that each of them can be shown in a message, used on a command line and used as part
/// of a file name without quoting.
pub fn check_identifier(name: &str, max_bytes: usize) -> Result<(), IdentifierFault> {
    if name.len() > max_bytes {
        return Err(IdentifierFault::TooLong {
            found: name.len(),
            maximum: max_bytes,
        });
    }
    check_characters(name)
}

/// Checks that `name` is an identifier of at most `max_bytes` bytes that can also be the
/// name of a file or folder on every system.
///
/// On top of [`check_identifier`], the name may not be the name of a Windows device (`CON`,
/// `nul.json`, `COM1`, ...) and may not end in a dot, which Windows drops: `runs/a.` and
/// `runs/a` are the same folder there. The name of a run, a model and a dataset follow
/// this rule.
pub fn check_file_identifier(name: &str, max_bytes: usize) -> Result<(), IdentifierFault> {
    check_identifier(name, max_bytes)?;
    if is_device_name(name) {
        Err(IdentifierFault::DeviceName)
    } else if name.ends_with('.') {
        Err(IdentifierFault::EndsWithDot)
    } else {
        Ok(())
    }
}

/// Defines a kind of identifier: text with its own type, so that a node id cannot be passed
/// where a block id is expected.
macro_rules! identifier_type {
    ($(#[$attribute:meta])* $name:ident) => {
        $(#[$attribute])*
        #[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
        #[serde(transparent)]
        pub struct $name(String);

        impl $name {
            /// Wraps `value` without checking it. Whether it follows the rule of
            /// [`check_identifier`] is checked where it is used, for example by
            /// [`order`](crate::order).
            pub fn new(value: impl Into<String>) -> Self {
                Self(value.into())
            }

            /// The identifier as text.
            pub fn as_str(&self) -> &str {
                &self.0
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str(&self.0)
            }
        }

        impl From<&str> for $name {
            fn from(value: &str) -> Self {
                Self::new(value)
            }
        }

        impl From<String> for $name {
            fn from(value: String) -> Self {
                Self::new(value)
            }
        }
    };
}

identifier_type! {
    /// The name of one node, unique within its graph.
    NodeId
}

identifier_type! {
    /// The name of a block in the registry, for example `std.linear`.
    BlockId
}
