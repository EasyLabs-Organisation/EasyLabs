//! Why an entry was not installed. Each kind has a stable code.

use crate::{
    Mismatch, SourceError,
    errors::{Mismatches, is_or_are, it_or_them},
    names::Quoted,
};

/// Why an entry was not installed.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum InstallError {
    /// The catalog does not list the entry.
    #[error("the catalog does not list \"{id}\"")]
    UnknownEntry {
        /// The id asked for.
        id: String,
    },
    /// The entry is announced, but its files are not published yet.
    #[error("\"{id}\" is not available yet")]
    NotYetAvailable {
        /// The id.
        id: String,
    },
    /// The entry does not fit this computer, and the caller did not allow that.
    #[error("\"{id}\" does not fit this computer: {}", Mismatches(.mismatches))]
    NotSuitable {
        /// The id.
        id: String,
        /// Why it does not fit.
        mismatches: Vec<Mismatch>,
    },
    /// Entries the entry depends on are not installed.
    #[error("\"{id}\" needs {} installed first", Quoted(.missing))]
    MissingDependencies {
        /// The id.
        id: String,
        /// What is missing, in the order to install it.
        missing: Vec<String>,
    },
    /// The entry is being installed or removed already.
    #[error("\"{id}\" is being installed or removed already")]
    Busy {
        /// The id.
        id: String,
    },
    /// The source announces another length than the catalog lists.
    #[error("the source offers \"{path}\" with {announced} bytes, the catalog lists {expected}")]
    LengthMismatch {
        /// The path of the file.
        path: String,
        /// The size in the catalog.
        expected: u64,
        /// The size the source announced.
        announced: u64,
    },
    /// The source delivered more bytes than the catalog lists; loading stopped at once.
    #[error("the source delivered more than the {expected} bytes of \"{path}\"")]
    TooLarge {
        /// The path of the file.
        path: String,
        /// The size in the catalog.
        expected: u64,
    },
    /// The source ended before the size the catalog lists.
    #[error("the source delivered {received} of the {expected} bytes of \"{path}\"")]
    Truncated {
        /// The path of the file.
        path: String,
        /// The size in the catalog.
        expected: u64,
        /// The bytes that came.
        received: u64,
    },
    /// The file does not have the checksum the catalog lists.
    #[error("\"{path}\" has the SHA-256 checksum {found}, the catalog lists {expected}")]
    ChecksumMismatch {
        /// The path of the file.
        path: String,
        /// The checksum in the catalog.
        expected: String,
        /// The checksum of what came.
        found: String,
    },
    /// The install was cancelled; nothing of it was kept.
    #[error("installing \"{id}\" was cancelled")]
    Cancelled {
        /// The id.
        id: String,
    },
    /// A step on disk failed.
    #[error("installing failed while {operation} \"{path}\": {detail}")]
    Io {
        /// The step.
        operation: &'static str,
        /// The path it worked on.
        path: String,
        /// What the system reported.
        detail: String,
    },
    /// Files that are not provably EasyLabs's stand where the new version has to go.
    /// Nothing was replaced; the installed version, if any, is as it was.
    #[error(
        "\"{id}\" was not installed: {} in its folder {} not written by EasyLabs or changed since, and would be replaced; move {} away and try again",
        Quoted(.paths),
        is_or_are(.paths),
        it_or_them(.paths)
    )]
    WouldReplace {
        /// The id.
        id: String,
        /// The paths below the folder of the entry; `.` is the place of the folder itself.
        paths: Vec<String>,
    },
    /// An earlier change of the entry did not finish and cannot be finished now. Its
    /// journal stays, and the entry is shown as damaged.
    #[error("an earlier change of \"{id}\" did not finish and cannot be finished now: {detail}")]
    Unfinished {
        /// The id.
        id: String,
        /// What stops it.
        detail: String,
    },
    /// The installed version came from a newer catalog than the one this value uses, for
    /// example because another window or program took a newer catalog meanwhile. Nothing
    /// was changed: an older catalog never replaces what a newer one installed.
    #[error(
        "\"{id}\" was installed from catalog revision {installed_from}, newer than the revision {current} in use here; check for updates first"
    )]
    OlderCatalog {
        /// The id.
        id: String,
        /// The revision of the catalog the installed version came from.
        installed_from: u64,
        /// The revision of the catalog in use here.
        current: u64,
    },
    /// The catalog lists the entry differently than in the offer the person agreed to (for
    /// example another version, source, licence, file or checksum). Nothing was installed;
    /// show the new offer and ask again.
    #[error(
        "the offer for \"{id}\" changed after it was agreed to (agreed: version {agreed}, listed now: version {listed}); nothing was installed, look at the new offer and confirm it again"
    )]
    OfferChanged {
        /// The id.
        id: String,
        /// The version of the offer agreed to.
        agreed: String,
        /// The version the catalog lists now.
        listed: String,
    },
    /// The receipt of the new version would not be readable under the limits in use, so
    /// the version would show as damaged; nothing was installed.
    #[error("the receipt of \"{id}\" cannot be read back ({detail}); nothing was installed")]
    ReceiptNotReadable {
        /// The id.
        id: String,
        /// Why it cannot be read.
        detail: String,
    },
    /// The entry, or an entry it replaces files of, is in use, in this or another
    /// process (see [`Components::open_for_use`](crate::Components::open_for_use)); it was
    /// not replaced.
    #[error(
        "\"{id}\" is in use, for example by a running training; it was not replaced. Close what uses it and try again"
    )]
    InUse {
        /// The id of the entry in use.
        id: String,
    },
    /// How much space is free on the disk of the components could not be found out, and
    /// the profile did not say either. Nothing was installed: too little room would stop
    /// the install halfway.
    #[error(
        "\"{id}\" was not installed: how much space is free on the disk could not be found out ({detail})"
    )]
    SpaceUnknown {
        /// The id.
        id: String,
        /// What the system reported.
        detail: String,
    },
    /// The source could not deliver. The code is the code of the [`SourceError`].
    #[error(transparent)]
    Source(#[from] SourceError),
}

impl InstallError {
    /// The stable code of this kind of error.
    pub fn code(&self) -> &'static str {
        match self {
            Self::UnknownEntry { .. } => "EL-COMP-301",
            Self::NotYetAvailable { .. } => "EL-COMP-302",
            Self::NotSuitable { .. } => "EL-COMP-303",
            Self::MissingDependencies { .. } => "EL-COMP-304",
            Self::Busy { .. } => "EL-COMP-305",
            Self::LengthMismatch { .. } => "EL-COMP-306",
            Self::TooLarge { .. } => "EL-COMP-307",
            Self::Truncated { .. } => "EL-COMP-308",
            Self::ChecksumMismatch { .. } => "EL-COMP-309",
            Self::Cancelled { .. } => "EL-COMP-310",
            Self::Io { .. } => "EL-COMP-311",
            Self::WouldReplace { .. } => "EL-COMP-312",
            Self::Unfinished { .. } => "EL-COMP-313",
            Self::OlderCatalog { .. } => "EL-COMP-314",
            Self::OfferChanged { .. } => "EL-COMP-315",
            Self::ReceiptNotReadable { .. } => "EL-COMP-316",
            Self::InUse { .. } => "EL-COMP-317",
            Self::SpaceUnknown { .. } => "EL-COMP-318",
            Self::Source(error) => error.code(),
        }
    }
}
