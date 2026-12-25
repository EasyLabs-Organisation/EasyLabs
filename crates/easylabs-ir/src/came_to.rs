//! What a step came to that reported an error.
//!
//! A step can take effect and report an error all the same: the server of a network drive
//! carried it out, and the connection dropped before the answer arrived. The error alone
//! therefore says nothing about the names. After every failed try of a step that gives a
//! file its name, the write looks which file has the names now ([`settle`]), and goes by
//! that.

use crate::disk::{Disk, Identity, is_source_replaced, nothing_has_the_name, says_no_hard_links};
use std::{
    io::{self, ErrorKind},
    path::Path,
};

/// Whether a name holds a file the write knows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Holds {
    /// It does.
    Yes,
    /// Nothing has the name, or another file does.
    No,
    /// The system did not say, for example because the drive cannot be reached.
    Unknown,
}

/// Whether the name `path` holds the file `file` now.
pub(crate) fn holds(disk: &dyn Disk, path: &Path, file: Identity) -> Holds {
    match disk.identity(path) {
        Ok(now) if now == file => Holds::Yes,
        Ok(_) => Holds::No,
        Err(error) if nothing_has_the_name(&error) => Holds::No,
        Err(_) => Holds::Unknown,
    }
}

/// A step that gives a file a name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Naming {
    /// A hard link: the old name stays.
    Link,
    /// A rename, replacing or not: the old name goes in the same step.
    Rename,
}

/// What a step that gives a file a name came to.
#[derive(Debug)]
pub(crate) enum Came {
    /// The file has the new name, and may still have the old one.
    Linked,
    /// The file has the new name, and the old name does not hold it any more.
    Renamed,
    /// The step reported this error, and what the names hold does not say whether it took
    /// effect. It is not tried again.
    Unknown(io::Error),
}

/// Says what a try of the step `naming` came to that was to give `from`, the file `source`,
/// the name `path` and reported `error`: `Err` with the same error only if it changed
/// nothing, so that it may be tried again.
///
/// A rename is told by the old name: while that holds the file, nothing happened. A link is
/// told by the new one. Without `source` files cannot be told apart, and only what is
/// certain without that counts.
pub(crate) fn settle(
    disk: &dyn Disk,
    naming: Naming,
    from: &Path,
    source: Option<Identity>,
    path: &Path,
    error: io::Error,
) -> io::Result<Came> {
    // The check before the step refused it, or the file system has no such step.
    if is_source_replaced(&error) || says_no_hard_links(&error) {
        return Err(error);
    }
    let Some(source) = source else {
        let certainly_nothing = match naming {
            Naming::Link => match disk.look(path) {
                Ok(_) => error.kind() == ErrorKind::AlreadyExists,
                Err(look) => nothing_has_the_name(&look),
            },
            Naming::Rename => disk.look(from).is_ok(),
        };
        return if certainly_nothing {
            Err(error)
        } else {
            Ok(Came::Unknown(error))
        };
    };
    let (new, old) = (holds(disk, path, source), holds(disk, from, source));
    match (naming, new, old) {
        (Naming::Rename, _, Holds::Yes) | (Naming::Link, Holds::No, _) => Err(error),
        (_, Holds::Yes, Holds::No) | (Naming::Rename, Holds::Yes, Holds::Unknown) => {
            Ok(Came::Renamed)
        }
        (Naming::Link, Holds::Yes, _) => Ok(Came::Linked),
        _ => Ok(Came::Unknown(error)),
    }
}
