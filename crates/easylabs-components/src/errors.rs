//! The errors of installing, removing, verifying and updating. Each kind has a stable code.

use crate::{CatalogError, Damage, Mismatch, NameFault, SourceError, names::Quoted};

pub use crate::install_error::InstallError;
use std::fmt;

/// The mismatches of an entry as one text: `a; b`.
pub(crate) struct Mismatches<'a>(pub(crate) &'a [Mismatch]);

impl fmt::Display for Mismatches<'_> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (index, mismatch) in self.0.iter().enumerate() {
            if index > 0 {
                formatter.write_str("; ")?;
            }
            write!(formatter, "{mismatch}")?;
        }
        Ok(())
    }
}

/// "remove that first" or "remove them first".
fn that_or_them(names: &[String]) -> &'static str {
    if names.len() == 1 { "that" } else { "them" }
}

/// "is" or "are".
pub(crate) fn is_or_are(names: &[String]) -> &'static str {
    if names.len() == 1 { "is" } else { "are" }
}

/// "it" or "them".
pub(crate) fn it_or_them(names: &[String]) -> &'static str {
    if names.len() == 1 { "it" } else { "them" }
}

/// "needs" or "need".
fn needs_or_need(names: &[String]) -> &'static str {
    if names.len() == 1 { "needs" } else { "need" }
}

/// Why an entry was not removed.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum RemoveError {
    /// The id is not a valid entry id, so it names no folder of an entry.
    #[error("\"{id}\" is not an entry id: {fault}")]
    InvalidId {
        /// The id given.
        id: String,
        /// What is wrong with it.
        fault: NameFault,
    },
    /// The entry is not installed.
    #[error("\"{id}\" is not installed")]
    NotInstalled {
        /// The id.
        id: String,
    },
    /// Other installed entries depend on it.
    #[error(
        "\"{id}\" cannot be removed: {} {} it; remove {} first",
        Quoted(.dependents),
        needs_or_need(.dependents),
        that_or_them(.dependents)
    )]
    RequiredBy {
        /// The id.
        id: String,
        /// The installed entries that depend on it.
        dependents: Vec<String>,
    },
    /// The entry is being installed or removed already.
    #[error("\"{id}\" is being installed or removed already")]
    Busy {
        /// The id.
        id: String,
    },
    /// The entry is in use, in this or another process (see
    /// [`Components::open_for_use`](crate::Components::open_for_use)); nothing was removed.
    #[error(
        "\"{id}\" is in use, for example by a running training; nothing was removed. Close what uses it and try again"
    )]
    InUse {
        /// The id of the entry in use.
        id: String,
    },
    /// The place of the folder of the entry holds a file or a link, which EasyLabs did
    /// not make; it was kept.
    #[error(
        "\"{id}\" was not removed: its place holds a file or a link that EasyLabs did not make; it was kept"
    )]
    NotAFolder {
        /// The id.
        id: String,
    },
    /// An earlier change of the entry did not finish and cannot be finished now.
    #[error("an earlier change of \"{id}\" did not finish and cannot be finished now: {detail}")]
    Unfinished {
        /// The id.
        id: String,
        /// What stops it.
        detail: String,
    },
    /// A step on disk failed.
    #[error("removing failed while {operation} \"{path}\": {detail}")]
    Io {
        /// The step.
        operation: &'static str,
        /// The path it worked on.
        path: String,
        /// What the system reported.
        detail: String,
    },
}

impl RemoveError {
    /// The stable code of this kind of error.
    pub fn code(&self) -> &'static str {
        match self {
            Self::InvalidId { .. } => "EL-COMP-401",
            Self::NotInstalled { .. } => "EL-COMP-402",
            Self::RequiredBy { .. } => "EL-COMP-403",
            Self::Busy { .. } => "EL-COMP-404",
            Self::Io { .. } => "EL-COMP-405",
            Self::NotAFolder { .. } => "EL-COMP-406",
            Self::Unfinished { .. } => "EL-COMP-407",
            Self::InUse { .. } => "EL-COMP-408",
        }
    }
}

/// Why "check for updates" did not take the catalog of the source.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum UpdateError {
    /// The source could not deliver. The code is the code of the [`SourceError`].
    #[error(transparent)]
    Source(#[from] SourceError),
    /// The catalog of the source is not valid. The code is the code of the
    /// [`CatalogError`].
    #[error(transparent)]
    Catalog(#[from] CatalogError),
    /// The catalog of the source is older than the current one.
    #[error("the source offers catalog revision {offered}, older than the current {current}")]
    Older {
        /// The current revision.
        current: u64,
        /// The revision of the source.
        offered: u64,
    },
    /// The source offers the current revision with other content.
    #[error("the source offers catalog revision {revision} with other content than this one")]
    Conflict {
        /// The revision.
        revision: u64,
    },
    /// The new catalog could not be stored.
    #[error("the catalog could not be stored at \"{path}\": {detail}")]
    Store {
        /// Where it was to be stored.
        path: String,
        /// What went wrong.
        detail: String,
    },
}

impl UpdateError {
    /// The stable code of this kind of error.
    pub fn code(&self) -> &'static str {
        match self {
            Self::Source(error) => error.code(),
            Self::Catalog(error) => error.code(),
            Self::Older { .. } => "EL-COMP-201",
            Self::Conflict { .. } => "EL-COMP-202",
            Self::Store { .. } => "EL-COMP-203",
        }
    }
}

/// Why the folder of the components could not be opened or cleaned up.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum StoreError {
    /// A step on disk failed.
    #[error("the components folder failed while {operation} \"{path}\": {detail}")]
    Io {
        /// The step.
        operation: &'static str,
        /// The path it worked on.
        path: String,
        /// What the system reported.
        detail: String,
    },
}

impl StoreError {
    /// The stable code of this kind of error.
    pub fn code(&self) -> &'static str {
        match self {
            Self::Io { .. } => "EL-COMP-501",
        }
    }
}

/// Why an installed entry did not pass the check of its checksums.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum VerifyError {
    /// The entry is not installed.
    #[error("\"{id}\" is not installed")]
    NotInstalled {
        /// The id.
        id: String,
    },
    /// The folder of the entry is not a complete installation.
    #[error("\"{id}\" is damaged: {damage}")]
    Damaged {
        /// The id.
        id: String,
        /// What is wrong.
        damage: Damage,
    },
    /// A file does not have the checksum of the receipt.
    #[error("\"{path}\" has the SHA-256 checksum {found} instead of {expected}")]
    ChecksumMismatch {
        /// The path of the file.
        path: String,
        /// The checksum in the receipt.
        expected: String,
        /// The checksum on disk.
        found: String,
    },
    /// A file could not be read.
    #[error("checking failed while reading \"{path}\": {detail}")]
    Io {
        /// The path of the file.
        path: String,
        /// What the system reported.
        detail: String,
    },
    /// The entry is being installed, updated, repaired or removed right now, in this or
    /// another process; it can be checked and used once that is done.
    #[error(
        "\"{id}\" is being installed, updated, repaired or removed right now; try again when that is done"
    )]
    Busy {
        /// The id.
        id: String,
    },
    /// The id is not a valid entry id.
    #[error("\"{id}\" is not an entry id: {fault}")]
    InvalidId {
        /// The id given.
        id: String,
        /// What is wrong with it.
        fault: NameFault,
    },
    /// The check found files that are not as listed (`found`, the first of them), and
    /// what it found could not be written down for the state of the entry. The entry is
    /// shown as damaged while this program runs; after a restart only a new check finds
    /// it again.
    #[error("{found}; what the check found could not be noted: {detail}")]
    NotNoted {
        /// What the check found first.
        found: Box<VerifyError>,
        /// What the system reported when it was to be written.
        detail: String,
    },
}

impl VerifyError {
    /// The stable code of this kind of error.
    pub fn code(&self) -> &'static str {
        match self {
            Self::NotInstalled { .. } => "EL-COMP-601",
            Self::Damaged { .. } => "EL-COMP-602",
            Self::ChecksumMismatch { .. } => "EL-COMP-603",
            Self::Io { .. } => "EL-COMP-604",
            Self::InvalidId { .. } => "EL-COMP-605",
            Self::Busy { .. } => "EL-COMP-606",
            Self::NotNoted { .. } => "EL-COMP-607",
        }
    }
}
