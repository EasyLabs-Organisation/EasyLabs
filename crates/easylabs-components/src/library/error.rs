//! Why the library did not do what it was asked.

use super::Hold;
use crate::{CatalogError, InstallError, RemoveError, StoreError};
use std::fmt;

impl fmt::Display for Hold {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::RevisionUnverified => formatter.write_str("the revision is not verified"),
            Self::SizeUnverified { path } => {
                write!(formatter, "the size of \"{path}\" is not verified")
            }
            Self::ChecksumUnverified { path } => {
                write!(formatter, "the checksum of \"{path}\" is not verified")
            }
            Self::AccountAtPublisher => formatter.write_str("the publisher wants an account"),
            Self::ConsentAtPublisher => {
                formatter.write_str("the publisher wants its terms agreed to first")
            }
        }
    }
}

/// The holds as one text: `a; b`.
struct Holds<'a>(&'a [Hold]);

impl fmt::Display for Holds<'_> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (index, hold) in self.0.iter().enumerate() {
            if index > 0 {
                formatter.write_str("; ")?;
            }
            write!(formatter, "{hold}")?;
        }
        Ok(())
    }
}

/// Why the library did not load, check or delete an entry. Each kind has a stable code.
///
/// After [`LibraryError::Interrupted`] and [`LibraryError::Cancelled`] what came so far
/// stays, and the next load goes on from there. After every other error of a load nothing
/// new is in place: an installed version is as it was.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum LibraryError {
    /// The library catalog does not list the entry.
    #[error("the library does not list \"{id}\"")]
    UnknownEntry {
        /// The id asked for.
        id: String,
    },
    /// The entry is listed but not released for loading.
    #[error("\"{id}\" is not released for loading: {}", Holds(.holds))]
    NotReleased {
        /// The id.
        id: String,
        /// Why.
        holds: Vec<Hold>,
    },
    /// The catalog lists the entry differently than in the offer the person agreed to.
    #[error("the offer for \"{id}\" changed after it was agreed to; nothing was loaded")]
    OfferChanged {
        /// The id.
        id: String,
    },
    /// The entry is larger than the limit for one entry.
    #[error("\"{id}\" has {bytes} bytes, more than the limit of {limit}")]
    EntryTooLarge {
        /// The id.
        id: String,
        /// Its size.
        bytes: u64,
        /// The limit.
        limit: u64,
    },
    /// The disk has not enough free space for what is still to load.
    #[error("{needed} bytes of free space are needed, {available} are free")]
    NotEnoughSpace {
        /// What is needed, with the reserve.
        needed: u64,
        /// What is free.
        available: u64,
    },
    /// The free space could not be found out.
    #[error("the free space on the disk could not be found out: {detail}")]
    SpaceUnknown {
        /// What the system reported.
        detail: String,
    },
    /// An address was refused before any request was sent to it.
    #[error("the address {address} is refused: {reason}")]
    AddressRefused {
        /// The address; only its host if a server redirected to it.
        address: String,
        /// Why.
        reason: String,
    },
    /// The source redirected to a host the entry does not allow.
    #[error("the source redirected to \"{host}\", which this entry does not allow")]
    RedirectRefused {
        /// The host.
        host: String,
    },
    /// The source redirected more often than allowed.
    #[error("the source redirected more than {limit} times")]
    TooManyRedirects {
        /// The limit.
        limit: usize,
    },
    /// The source answered with a status that is not a success.
    #[error("the source answered {address} with status {status}")]
    Status {
        /// The address.
        address: String,
        /// The status code.
        status: u16,
    },
    /// The source announced another length than the catalog lists.
    #[error("the source offers \"{path}\" with {announced} bytes, the catalog lists {expected}")]
    LengthMismatch {
        /// The path of the file.
        path: String,
        /// The length the catalog lists for what was asked.
        expected: u64,
        /// The length the source announced.
        announced: u64,
    },
    /// The source did not announce the length.
    #[error("the source did not announce the length of \"{path}\"")]
    LengthMissing {
        /// The path of the file.
        path: String,
    },
    /// The source sent another part of the file than was asked for.
    #[error("the source sent another part of \"{path}\" than was asked for: {detail}")]
    RangeMismatch {
        /// The path of the file.
        path: String,
        /// What it sent.
        detail: String,
    },
    /// The source sent more bytes than the catalog lists; loading stopped at once and what
    /// came of the file was deleted.
    #[error("the source sent more than the {expected} bytes of \"{path}\"")]
    TooLong {
        /// The path of the file.
        path: String,
        /// The size in the catalog.
        expected: u64,
    },
    /// The transfer stopped before the end. What came stays; loading again goes on there.
    #[error("the transfer of \"{path}\" stopped after {received} of {expected} bytes: {detail}")]
    Interrupted {
        /// The path of the file.
        path: String,
        /// The bytes of the file that are on disk.
        received: u64,
        /// The size in the catalog.
        expected: u64,
        /// What stopped it.
        detail: String,
    },
    /// The file does not have the checksum the catalog lists. It was deleted.
    #[error("\"{path}\" has the SHA-256 checksum {found}, the catalog lists {expected}")]
    ChecksumMismatch {
        /// The path of the file.
        path: String,
        /// The checksum in the catalog.
        expected: String,
        /// The checksum of what came.
        found: String,
    },
    /// The person stopped the load. What came stays; loading again goes on there.
    #[error("loading \"{id}\" was stopped")]
    Cancelled {
        /// The id.
        id: String,
    },
    /// No answer came from the source: no connection, a certificate that is not valid, a
    /// time-out.
    #[error("no answer from {address}: {detail}")]
    Transport {
        /// The address; only its host if a server redirected to it.
        address: String,
        /// What the transport reported.
        detail: String,
    },
    /// A step on disk failed.
    #[error("loading failed while {operation} \"{path}\": {detail}")]
    Io {
        /// The step.
        operation: &'static str,
        /// The path below the folder of the library.
        path: String,
        /// What the system reported.
        detail: String,
    },
    /// The disk became full while writing. What came stays.
    #[error("the disk is full; \"{path}\" could not be written")]
    StorageFull {
        /// The path below the folder of the library.
        path: String,
    },
    /// The answer about the source's revision could not be read.
    #[error("the answer of {address} could not be read: {detail}")]
    BadAnswer {
        /// The address.
        address: String,
        /// What is wrong with it.
        detail: String,
    },
    /// The catalog was refused. The code is the code of the [`CatalogError`].
    #[error(transparent)]
    Catalog(#[from] CatalogError),
    /// The folder of the library could not be opened. The code is the code of the
    /// [`StoreError`].
    #[error(transparent)]
    Store(#[from] StoreError),
    /// Putting the loaded files into place failed. The code is the code of the
    /// [`InstallError`].
    #[error(transparent)]
    Install(#[from] InstallError),
    /// Deleting failed. The code is the code of the [`RemoveError`].
    #[error(transparent)]
    Remove(#[from] RemoveError),
}

impl LibraryError {
    /// The stable code of this kind of error.
    pub fn code(&self) -> &'static str {
        match self {
            Self::UnknownEntry { .. } => "EL-COMP-701",
            Self::NotReleased { .. } => "EL-COMP-702",
            Self::OfferChanged { .. } => "EL-COMP-703",
            Self::EntryTooLarge { .. } => "EL-COMP-704",
            Self::NotEnoughSpace { .. } => "EL-COMP-705",
            Self::SpaceUnknown { .. } => "EL-COMP-706",
            Self::AddressRefused { .. } => "EL-COMP-707",
            Self::RedirectRefused { .. } => "EL-COMP-708",
            Self::TooManyRedirects { .. } => "EL-COMP-709",
            Self::Status { .. } => "EL-COMP-710",
            Self::LengthMismatch { .. } => "EL-COMP-711",
            Self::LengthMissing { .. } => "EL-COMP-712",
            Self::RangeMismatch { .. } => "EL-COMP-713",
            Self::TooLong { .. } => "EL-COMP-714",
            Self::Interrupted { .. } => "EL-COMP-715",
            Self::ChecksumMismatch { .. } => "EL-COMP-716",
            Self::Cancelled { .. } => "EL-COMP-717",
            Self::Transport { .. } => "EL-COMP-718",
            Self::Io { .. } => "EL-COMP-719",
            Self::StorageFull { .. } => "EL-COMP-720",
            Self::BadAnswer { .. } => "EL-COMP-721",
            Self::Catalog(error) => error.code(),
            Self::Store(error) => error.code(),
            Self::Install(error) => error.code(),
            Self::Remove(error) => error.code(),
        }
    }

    /// Whether what came so far stays and loading again goes on from there.
    pub fn can_resume(&self) -> bool {
        matches!(
            self,
            Self::Interrupted { .. }
                | Self::Cancelled { .. }
                | Self::Transport { .. }
                | Self::StorageFull { .. }
        )
    }
}
